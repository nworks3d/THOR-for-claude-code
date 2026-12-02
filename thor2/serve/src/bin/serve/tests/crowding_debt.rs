use super::*;
use model::item::{Binding, Item, Kind};

/// A crowded pool to write into: MAX_ITEMS items of equal weight already
/// claiming one moment, so the next arrival gets the note rather than a
/// refusal (a refusal needs HEAVIER rivals - see `model::store::capacity`).
/// `crowding_debt_within` with no time limit.
pub(super) fn crowding_debt(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    current_project: Option<&str>,
) -> Option<String> {
    crowding_debt_within(store, db_path, session_id, current_project, &serve::stop_budget::StopBudget::unlimited())
}

fn crowd_a_moment(store: &mut EventStore, project: &str) {
    const DISTINCT: [&str; 5] = [
        "a webhook retry backs off before it gives up entirely",
        "the estimator rounds a quote up to whole cents",
        "a spool label carries the batch it came from",
        "the scheduler skips a printer that is on hold",
        "an invoice number never restarts inside a year",
    ];
    for i in 0..model::item::MAX_ITEMS {
        let item = Item {
            id: format!("holder-{i}"),
            kind: Kind::Rule,
            text: DISTINCT[i % DISTINCT.len()].to_string(),
            bindings: vec![Binding::Moment(intent::Action::Deploy)],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("holder {i} turns out not to matter")),
            check: None,
        };
        model::store::declare(store, "earlier", "earlier", "t", &item).expect("fixture must store");
    }
}

fn crowded_newcomer(id: &str, project: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "a shipment label is printed once and never reprinted silently".to_string(),
        bindings: vec![Binding::Moment(intent::Action::Deploy)],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a label is reprinted without anyone noticing".to_string()),
        check: None,
    }
}

/// A crowded PATH pool: `MAX_ITEMS` items of equal weight claiming one
/// file, whose texts share no words with the path, so closeness separates
/// none of them from each other.
fn crowd_a_path(store: &mut EventStore, project: &str) {
    const DISTINCT: [&str; 5] = [
        "a webhook retry backs off before it gives up entirely",
        "the estimator rounds a quote up to whole cents",
        "a spool label carries the batch it came from",
        "the scheduler skips a printer that is on hold",
        "an invoice number never restarts inside a year",
    ];
    for i in 0..model::item::MAX_ITEMS {
        let item = Item {
            id: format!("pathholder-{i}"),
            kind: Kind::Rule,
            text: DISTINCT[i % DISTINCT.len()].to_string(),
            bindings: vec![Binding::Target {
                kind: model::item::TargetKind::Path,
                value: "server/app.js".to_string(),
            }],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("path holder {i} turns out not to matter")),
            check: None,
        };
        model::store::declare(store, "earlier", "earlier", "t", &item).expect("fixture must store");
    }
}

fn path_newcomer(id: &str, project: &str, text: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target {
            kind: model::item::TargetKind::Path,
            value: "server/app.js".to_string(),
        }],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("this newcomer turns out not to matter".to_string()),
        check: None,
    }
}

/// Why: `capacity` must not count only rivals of the
/// same weight or heavier and call the pool full - correct as a
/// deliberately pessimistic WRITE-time warning, wrong as the debt's
/// verdict, because equal weight outranks nothing and closeness settles
/// those ties at serve time. on a fact that had just
/// been folded INTO the shown four and was still asked about every turn,
/// with the `crowded-on-purpose` tag as the only offered exit - so
/// answering it honestly meant recording a decision that was false.
///
/// WRITTEN DIRECTLY TO THE LOG, NOT THROUGH `declare`, since a crowding
/// tightening made 2026-09: a fresh declare onto a Path anchor already
/// holding `MAX_ITEMS` rivals is now refused outright regardless of
/// weight (`model::store::full_reliable_anchor`), so this exact shape -
/// a fifth equal-weight rival sharing one Path - can no longer arise from
/// a normal write; `model::store::tests::
/// a_fifth_equal_weight_fact_on_a_full_path_anchor_is_refused` is that
/// proof. It can still arise in a store written before that rule existed,
/// or synced from a client that predates it, and `crowding_debt` has to
/// read whatever such a store actually holds correctly regardless of how
/// it got there - which is the one thing this test is still about.
#[test]
fn a_crowded_estimate_settles_itself_when_the_item_really_reaches_the_block() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_path(&mut store, "p");
    record_session_watermark(&db, "now");
    // Same weight and same pool, so the estimate still calls it full - but
    // its text shares words with the path, which is what wins the tie.
    let mine = path_newcomer("mine", "p", "the server app entry point stays free of route handlers");
    // Checked BEFORE `mine` exists anywhere in the store: `capacity` never
    // refuses a binding an item already stood on (see `full_reliable_
    // anchor`'s own doc comment), so asking after the direct append below
    // would find `mine`'s own live entry already holding this exact
    // binding and wrongly read as a harmless revise-in-place.
    assert!(
        matches!(model::store::capacity(&store, &mine), Ok(model::store::Capacity::Full(_))),
        "fixture sanity: the write-time estimate must still call this pool full"
    );
    let body = serde_json::to_string(&mine).unwrap();
    store
        .append_event(
            "legacy",
            "mine",
            "migration",
            thor_core::event_store::EventKind::FactCreated,
            "mine",
            None,
            &body,
        )
        .unwrap();

    assert!(
        crowding_debt(&store, &db, "now", None).is_none(),
        "an item the real ranker does show must not be asked about as though it were invisible"
    );
}

/// The new half: going forward, this exact shape is refused at the door
/// instead of quietly landing and waiting for the Stop-hook to notice.
#[test]
fn a_fifth_equal_weight_path_write_is_now_refused_before_it_ever_reaches_the_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_path(&mut store, "p");
    record_session_watermark(&db, "now");
    let mine = path_newcomer("mine", "p", "the server app entry point stays free of route handlers");

    let err = model::store::declare(&mut store, "mcp", "mcp", "t", &mine)
        .expect_err("a fifth rival on a full Path anchor is refused, not merely noted");
    assert!(format!("{err}").contains("pathholder-0"), "{err}");
    assert!(
        crowding_debt(&store, &db, "now", None).is_none(),
        "the refused write never landed, so this session owes no debt for it"
    );
}

/// AND HERE IS WHY THAT IS SAFE RATHER THAN A QUIET
/// LOSS OF COVERAGE. This test stands for "an item that really
/// cannot appear still holds the turn", proven with a DIRECTORY binding
/// as the one fixture its own author could find for "the estimate calls
/// it crowded and the real ranker agrees it is unreachable" - a plain
/// crowded PATH pool does not do it (recency lets an equal-weight
/// newcomer win, per `a_crowded_estimate_settles_itself_when_the_item_
/// really_reaches_the_block` above), and the test's own doc comment said
/// so: "a Dir binding reaches no automatic surface at all... so here the
/// estimate and the ranker agree, and the debt is owed".
///
/// That premise is the exact misconception Fix 1 (`Capacity::Broad`,
/// Closes: a directory anchor has reached the files inside
/// it (`normalize::target_matches`), so an all-directory
/// item is not the unreachable case this test needed - it is BROAD, and
/// `crowding_debt` now never asks `reaches_a_block` about one at all (see
/// `Capacity::Broad`'s own doc comment for the measured case: `serve why
/// --file` on a file under the exact same kind of anchor answered "1
/// item(s) apply"). Keeping this test would mean asserting the bug.
///
/// `a_directory_only_item_written_this_session_produces_no_crowding_debt`
/// above proves the corrected behaviour for the identical fixture shape.
/// No other construction for "estimate says Crowded, ranker says never
/// reachable" is known to this suite; `reaches_a_block` stays exercised
/// by every test around it that proves the estimate and the ranker CAN
/// disagree the other way (a crowded estimate that the ranker does show).
///
/// THE LAZINESS THIS REMOVES. The write response already said "this may
/// well never be shown there". Across two real sessions that note was
/// reported and then left alone, and the fact stayed invisible. A
/// maintenance step that depends on remembering works exactly as often as
/// people feel like it, which is the same defect the useful-mark had.
#[test]
fn a_fact_written_onto_a_full_place_holds_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    // What SessionStart does: mark where the log stood when we began.
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();

    let asked = crowding_debt(&store, &db, "now", None).expect("a crowded write must hold the turn");
    assert!(asked.contains("mine"), "{asked}");
    assert!(asked.contains("(2) fold it"), "it must say what to do, not just that something is wrong: {asked}");
    assert!(asked.contains("holder-0"), "it names the notes on the place: {asked}");
    assert!(asked.chars().count() <= 700, "it stays short: {} chars", asked.chars().count());
}

/// the install ran `serve retest --all --apply` from
/// inside a Claude session. Its revisions (actor and session id "retest")
/// landed above that session's watermark, so every Stop named one of them
/// as "stored this session". A write by THOR's own machine is never the
/// session's debt, whoever ran the command.
#[test]
fn a_retest_write_onto_a_full_place_is_never_this_sessions_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    for actor in model::store::RESERVED_ACTORS {
        let id = format!("retested-by-{actor}");
        let body = serde_json::to_string(&crowded_newcomer(&id, "p")).unwrap();
        store
            .append_event(
                "retest",
                "retest",
                actor,
                thor_core::event_store::EventKind::FactRevised,
                &id,
                None,
                &body,
            )
            .unwrap();
    }
    assert!(
        crowding_debt(&store, &db, "now", None).is_none(),
        "a write by one of THOR's own actors is not this session's"
    );
    // Fixture sanity: the same item written by the session itself holds.
    let mut mine = crowded_newcomer("mine", "p");
    mine.text = "a quote never ships before the spool is counted twice".to_string();
    model::store::declare(&mut store, "now", "now", "t", &mine).unwrap();
    let asked = crowding_debt(&store, &db, "now", None).expect("a real session write must still hold");
    assert!(asked.contains("mine"), "{asked}");
    assert!(!asked.contains("retested"), "{asked}");
}

/// A write stamped with another real session's id is that session's, even
/// though it landed above this session's watermark.
#[test]
fn another_sessions_stamped_write_is_not_this_sessions_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "other-session", "other-session", "mcp", &crowded_newcomer("theirs", "p")).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_none(), "another session's write is not ours");
}

/// A write stamped with this session's own id still holds the turn.
#[test]
fn a_write_stamped_with_this_sessions_own_id_holds_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "now", "now", "mcp", &crowded_newcomer("mine", "p")).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_some());
}

/// It asks about what YOU made, never about somebody else's backlog. A
/// session that wrote nothing crowded ends silently.
#[test]
fn an_earlier_sessions_crowded_fact_is_never_this_sessions_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    // Written BEFORE this session began - the watermark is taken after it.
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("theirs", "p")).unwrap();
    record_session_watermark(&db, "today");

    assert!(crowding_debt(&store, &db, "today", None).is_none(), "a fresh session inherits no older mess");
    assert!(
        crowding_debt(&store, &db, "never-started", None).is_none(),
        "a session whose start was never seen must stay silent, never inherit everything"
    );
}

/// IT CARRIES NO STATE, so it clears by construction. Retracting the fact
/// is one of the three ways out, and nothing has to be told about it.
#[test]
fn retracting_the_crowded_fact_clears_the_debt_with_nothing_to_update() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_some(), "fixture sanity");

    model::store::retract(&mut store, "mcp", "mcp", "t", "mine", "folded into the item that already said it", None)
        .unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_none(), "folding it away settles it, with no marker to update");
}

/// The other way out: move it somewhere with room. Same story - the debt
/// is derived from the store as it stands, so re-anchoring settles it.
#[test]
fn re_anchoring_it_somewhere_with_room_clears_the_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    let mine = crowded_newcomer("mine", "p");
    model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_some(), "fixture sanity");

    let mut moved = mine.clone();
    moved.bindings = vec![Binding::Target {
        kind: model::item::TargetKind::Path,
        value: "server/lib/labels.js".to_string(),
    }];
    model::store::revise(&mut store, "mcp", "mcp", "t", &mine, &moved).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_none(), "a place with room settles it");
}

/// The cross-session leak this closes, two Claude
/// sessions share one store, every tool-server write is stamped the
/// constant "mcp", so the second session's writes land above the first's
/// watermark and read as the first's own. The item's PROJECT is the signal
/// the id is not - a session working in one repo is nagged only about
/// crowded facts in that repo, or global ones, never another repo's.
#[test]
fn a_crowded_fact_in_another_project_does_not_nag_this_session() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("theirs", "p")).unwrap();

    // A session working in a DIFFERENT project hears nothing about it.
    assert!(
        crowding_debt(&store, &db, "now", Some("other-repo")).is_none(),
        "a fact scoped to another project was another session's write, not this one's"
    );
    // It is set aside, so the next Stop in that project does not read it from the store again.
    let seen = serve::crowding_seen::load(&db, "now").unwrap();
    assert_eq!(
        (seen.pending.len(), seen.elsewhere, seen.elsewhere_for.as_deref()),
        (0, vec!["theirs".to_string()], Some("other-repo")),
        "another project's note waits aside until the session's project changes"
    );
    assert!(crowding_debt(&store, &db, "now", Some("other-repo")).is_none());
    // The session whose project it belongs to still gets nagged.
    assert!(
        crowding_debt(&store, &db, "now", Some("p")).is_some(),
        "the session actually in that project must still hear it"
    );
    // With no project to route by, nothing is filtered - the watermark stands alone.
    assert!(
        crowding_debt(&store, &db, "now", None).is_some(),
        "an unresolved project falls back to the old behaviour"
    );
}

#[test]
fn prose_that_merely_contains_a_slash_or_a_dot_is_not_a_path() {
    assert_eq!(model::gate::candidate_literal("werk dev->prod bij en/of herstart"), None);
    assert_eq!(model::gate::candidate_literal("dat kost 15-20 min. in totaal"), None);
    assert_eq!(
        model::gate::candidate_literal("wijzig files/deploy-watcher.sh en push"),
        Some("files/deploy-watcher.sh".to_string())
    );
}

/// The THIRD way out, and the only one the message
/// promised without the code honouring it. Saying "it belongs here" in a
/// reply settled nothing, so the debt re-fired every turn and the only
/// escape left was deleting a true fact.
#[test]
fn judging_the_crowd_deserved_settles_the_debt_without_moving_anything() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    let mine = crowded_newcomer("mine", "p");
    model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_some(), "fixture sanity");

    let mut judged = mine.clone();
    judged.tags.push(model::store::CROWDED_ON_PURPOSE_TAG.to_string());
    model::store::revise(&mut store, "mcp", "mcp", "t", &mine, &judged).unwrap();
    assert!(
        crowding_debt(&store, &db, "now", None).is_none(),
        "a recorded decision settles it, with the item exactly as crowded as before"
    );
}

/// Why: in a session that had just
/// thinned 39 crowded facts: the tag is matched WHOLE, so writing it with a
/// reason attached settles nothing and the debt asks again every turn. The
/// worker had every reason to attach one - the neighbouring `no-literal`
/// exit REQUIRES a reason - so the two exits read as one convention and are
/// opposites. This is the trap; the next test is the message that names it.
#[test]
fn a_reason_appended_to_the_tag_does_not_settle_the_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    let mine = crowded_newcomer("mine", "p");
    model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();

    let mut judged = mine.clone();
    judged.tags.push(format!(
        "{}:de plek is eerlijk vol met zwaardere regels",
        model::store::CROWDED_ON_PURPOSE_TAG
    ));
    model::store::revise(&mut store, "mcp", "mcp", "t", &mine, &judged).unwrap();
    assert!(
        crowding_debt(&store, &db, "now", None).is_some(),
        "a reason attached to the tag is not the tag - the debt must keep asking, \
             which is exactly why the message has to say so"
    );
}

/// THE CONTRADICTION THIS CLOSES, reported by a session evaluation on
/// The owner's standing requirement is zero crowding, while this
/// message offered "sometimes the place is honestly full of heavier things"
/// as an unconditional third exit. Both cannot be true, and a worker who
/// follows the message ends up in breach of the requirement.
///
/// The condition that makes exit 3 honest is narrow and now stated: seats
/// held by rules that can each REFUSE a write. Those cannot be archived (the
/// gate turns that down) and folding one would spend a check. A seat held by
/// a description is the opposite case - it should be archived so the rule
/// that can block takes the seat.
#[test]
fn leaving_it_is_offered_only_for_seats_held_by_rules_that_can_refuse() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    let mine = crowded_newcomer("mine", "p");
    model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();

    let message = crowding_debt(&store, &db, "now", None).expect("fixture sanity");
    assert!(
        message.contains("only if all of them are rules that can refuse a call"),
        "exit 3 must name the condition that makes it honest"
    );
    assert!(
        !message.contains("full of heavier things"),
        "the unconditional wording contradicted the owner's zero-crowding requirement"
    );
}

/// A trap the code cannot forgive has to be named where the worker reads it.
/// The `no-literal` exit already states its own form; this one did not, and
/// that asymmetry is what cost a session an hour.
#[test]
fn the_message_says_the_tag_counts_only_bare() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    let mine = crowded_newcomer("mine", "p");
    model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();

    let message = crowding_debt(&store, &db, "now", None).expect("fixture sanity");
    // The exact call is given with the tag written out whole, so there is no way to append a reason to it.
    assert!(
        message.contains("tags: [its tags plus 'crowded-on-purpose']"),
        "the message must give the tag exactly as it counts: {message}"
    );
}

/// The tag settles the DEBT, not the crowding. An item that took exit 3 is
/// still crowded out, and every count that measures reach must still say so
/// - otherwise the escape hatch would quietly improve the numbers.
#[test]
fn taking_the_third_exit_does_not_pretend_the_place_has_room() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    let mut mine = crowded_newcomer("mine", "p");
    mine.tags.push(model::store::CROWDED_ON_PURPOSE_TAG.to_string());
    model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();
    assert!(
        matches!(model::store::capacity(&store, &mine), Ok(model::store::Capacity::Crowded(_))),
        "the tag is a decision about the debt, never a claim that the place is free"
    );
}

/// Why: (Printer-stuff session):
/// `claude-app-sandbox-echte-schijf-via-wmi` and `nas-naar-prullenbak-
/// via-rename-naar-recycle`, both bound to a directory only, were nagged
/// at Stop although `serve why --file` on a file under the anchor
/// answered "1 item(s) apply; the block would show 1" - the place was
/// never full, the advisory was read as a displacement. A directory-only
/// item's note is `Capacity::Broad`, not `Capacity::Crowded` (see that
/// variant's own doc comment), and this debt only ever reacts to
/// `Crowded` - so it must stay silent for one, however many files the
/// directory reaches.
#[test]
fn a_directory_only_item_written_this_session_produces_no_crowding_debt() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    record_session_watermark(&db, "now");
    let mut mine = crowded_newcomer("dir-only-mine", "p");
    mine.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: "src/deep".to_string() }];
    model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();

    assert!(
        crowding_debt(&store, &db, "now", None).is_none(),
        "a directory-only item's note is Broad, never Crowded, and must never be read as debt"
    );
}

/// A note with room: it lands on a file nobody else claims.
fn roomy(id: &str) -> Item {
    let mut item = path_newcomer(id, "p", "the nightly report is written before the first quote of the day");
    item.bindings = vec![Binding::Target { kind: model::item::TargetKind::Path, value: "reports/nightly.txt".to_string() }];
    item
}

fn spent() -> serve::stop_budget::StopBudget {
    serve::stop_budget::StopBudget::with_limit(std::time::Duration::ZERO)
}

/// A second Stop with nothing new looks at nothing: a spent budget is never
/// asked, because there is no note to ask it about.
#[test]
fn a_second_stop_with_nothing_new_examines_zero_notes() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &roomy("fine")).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_none());
    let seen = serve::crowding_seen::load(&db, "now").expect("the first Stop keeps its progress");
    assert!(seen.pending.is_empty());

    let budget = spent();
    assert!(crowding_debt_within(&store, &db, "now", None, &budget).is_none());
    assert!(!budget.skipped(), "nothing was left to examine, so no step asked for time");
}

/// A note found fine is not looked at again: it stays fine here even when
/// the place it sits on fills up afterwards.
#[test]
fn a_note_found_fine_is_not_examined_again() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_none(), "an empty pool has room");
    crowd_a_moment(&mut store, "p");
    assert!(crowding_debt(&store, &db, "now", None).is_none(), "already found fine, so not asked about again");
}

/// A note written after the stored position is examined at the next Stop.
#[test]
fn a_note_written_after_the_stored_position_is_examined() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &roomy("fine")).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_none());
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
    let asked = crowding_debt(&store, &db, "now", None).expect("the new crowded note holds the turn");
    assert!(asked.contains("mine") && asked.contains("(2) fold it"), "{asked}");
}

/// A debt found at one Stop keeps holding at the next, with nothing new in
/// the log, until it is settled; then it stops, and the state forgets it.
#[test]
fn a_pending_debt_keeps_holding_until_it_is_settled() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
    let first = crowding_debt(&store, &db, "now", None).expect("fixture sanity");
    assert_eq!(serve::crowding_seen::load(&db, "now").unwrap().pending, vec!["mine".to_string()]);
    assert_eq!(crowding_debt(&store, &db, "now", None).as_deref(), Some(first.as_str()), "the same words at the next Stop");

    model::store::retract(&mut store, "mcp", "mcp", "t", "mine", "folded into the item that already said it", None).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_none());
    assert!(serve::crowding_seen::load(&db, "now").unwrap().pending.is_empty());
}

/// Tagging it crowded-on-purpose is another way out of a pending debt.
#[test]
fn a_pending_debt_ends_when_the_note_is_tagged_crowded_on_purpose() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    let mine = crowded_newcomer("mine", "p");
    model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_some());
    let mut tagged = mine.clone();
    tagged.tags.push(model::store::CROWDED_ON_PURPOSE_TAG.to_string());
    model::store::revise(&mut store, "mcp", "mcp", "t", &mine, &tagged).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_none());
    assert!(serve::crowding_seen::load(&db, "now").unwrap().pending.is_empty());
}

/// A session with no state behaves as before: it starts from its watermark.
#[test]
fn a_session_with_no_state_starts_from_its_watermark() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
    assert!(serve::crowding_seen::load(&db, "now").is_none());
    assert!(crowding_debt(&store, &db, "now", None).is_some());
    std::fs::remove_file(serve::crowding_seen::path(&db)).unwrap();
    assert!(crowding_debt(&store, &db, "now", None).is_some(), "a lost state file costs one full look, never a missed debt");
}

/// A spent budget leaves the notes it did not reach as owed, records the
/// skip, and the next Stop (with time) examines them.
#[test]
fn a_spent_budget_leaves_the_notes_for_the_next_stop() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let mut store = EventStore::new(&db).unwrap();
    crowd_a_moment(&mut store, "p");
    record_session_watermark(&db, "now");
    model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();

    let budget = spent();
    assert!(crowding_debt_within(&store, &db, "now", None, &budget).is_none(), "no time: nothing is said");
    assert!(budget.skipped());
    assert_eq!(serve::stop_budget::read(&db).count, 1);
    assert_eq!(serve::crowding_seen::load(&db, "now").unwrap().pending, vec!["mine".to_string()]);

    assert!(crowding_debt(&store, &db, "now", None).is_some(), "the next Stop catches up and holds the turn");
}
