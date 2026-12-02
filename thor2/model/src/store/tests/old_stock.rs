use super::*;

/// R8.21: a text change written by a bin through `revise` - on a note, or
/// on a wired rule - leaves the item undecided with no `teeth:` label.
#[test]
fn r8_21_a_bin_text_change_leaves_a_note_or_a_wired_rule_undecided_and_unlabelled() {
    let mut store = EventStore::in_memory().unwrap();
    let mut note = plain_note("bin-note");
    note.tags = vec![TEETH_NOTE_TAG.to_string()];
    declare_tried(&mut store, &note, &sealed(&note, RecordedVerdict::Note));
    let mut rewritten = note.clone();
    rewritten.text = format!("{} Also on tags.", note.text);
    revise(&mut store, "bin", "bin", "repair-project", &note, &rewritten).unwrap();
    assert!(matches!(current_verdict(&store, "bin-note"), CurrentVerdict::Undecided { .. }));
    assert!(!head_tags(&store, "bin-note").iter().any(|t| t.starts_with(TEETH_TAG_PREFIX)));

    let mut wired = force_push_rule("bin-wired");
    wired.tags = vec![TEETH_WIRED_TAG.to_string()];
    declare_tried(&mut store, &wired, &sealed(&wired, RecordedVerdict::RuleWired));
    let mut rewritten = wired.clone();
    rewritten.text = "Never run `git push --force` on main or on a release branch.".to_string();
    revise(&mut store, "bin", "bin", "restore-attribution", &wired, &rewritten).unwrap();
    assert_eq!(
        current_verdict(&store, "bin-wired"),
        undecided("its text changed after its last trial")
    );
    assert!(!head_tags(&store, "bin-wired").iter().any(|t| t.starts_with(TEETH_TAG_PREFIX)));
}

/// R8.20: a direct `revise` (as a bin would do it) that keeps `teeth:note`
/// and adds a forbidden check is refused with the note-track sentence.
#[test]
fn r8_20_a_bin_hanging_a_check_on_a_note_is_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let mut note = force_push_rule("bin-hang");
    note.check = None;
    note.tags = vec![TEETH_NOTE_TAG.to_string()];
    declare_tried(&mut store, &note, &sealed(&note, RecordedVerdict::Note));
    let mut hung = note.clone();
    hung.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    let err = revise(&mut store, "bin", "bin", "repair-project", &note, &hung).unwrap_err();
    assert!(err.to_string().contains("an item on the note track carries no check"), "{err}");
    assert!(err.to_string().contains("write it through remember/revise so THOR can try the new one"), "{err}");
    assert!(show(&store, "bin-hang").unwrap().check.is_none(), "nothing written");
}

/// K16 and R8.22: a `teeth:` label no record implies is refused on
/// declare and on revise; the record that implies it lets it in; a
/// label the head already carries is not new; removing one is allowed.
#[test]
fn k16_a_teeth_label_needs_the_record_that_implies_it() {
    let mut store = EventStore::in_memory().unwrap();
    let mut forged = force_push_rule("forged");
    forged.tags = vec![TEETH_PROVEN_TAG.to_string()];
    let before = store.get_all_events().unwrap().len();
    let err = declare(&mut store, "s", "l", "model", &forged).unwrap_err();
    assert!(err.to_string().contains("'teeth:proven-guard' starts with 'teeth:', which only THOR's own trial writes"), "{err}");
    assert_eq!(store.get_all_events().unwrap().len(), before, "nothing written");
    for retired in [TEETH_INFORMING_TAG, TEETH_NOT_TRIED_TAG, TEETH_REFUSES_LEGITIMATE_TAG, TEETH_ANCHOR_COLLAPSED_TAG, "teeth:hard"] {
        forged.tags = vec![retired.to_string()];
        assert!(declare(&mut store, "s", "l", "model", &forged).is_err(), "{retired} is never written again");
    }

    // The record implies wired: wired goes in, proven does not.
    let mut wired = force_push_rule("wired-by-record");
    wired.tags = vec![TEETH_PROVEN_TAG.to_string()];
    let record = sealed(&wired, RecordedVerdict::RuleWired);
    assert!(declare_in_scoped(&mut store, "s", "l", "a", &wired, None, None, Some(&record), None).is_err(), "the record does not imply proven");
    wired.tags = vec![TEETH_WIRED_TAG.to_string()];
    declare_tried(&mut store, &wired, &sealed(&wired, RecordedVerdict::RuleWired));

    // Carried: not new. Differing: refused. Removed: allowed.
    let mut carried = wired.clone();
    carried.tags.push("gotcha".to_string());
    revise(&mut store, "s", "l", "a", &wired, &carried).expect("a label the head carries is not new");
    let mut differing = carried.clone();
    differing.tags = vec![TEETH_PROVEN_TAG.to_string(), "gotcha".to_string()];
    assert!(revise(&mut store, "s", "l", "a", &carried, &differing).unwrap_err().to_string().contains("only THOR's own trial writes"));
    let mut removed = carried.clone();
    removed.tags = vec!["gotcha".to_string()];
    revise(&mut store, "s", "l", "a", &carried, &removed).expect("removing a label is always allowed");
}

/// R8.25 (D16): revising a wired rule into a Report is taken off the rule
/// track - refused without a because, landing with one.
#[test]
fn r8_25_moving_a_wired_rule_to_a_report_needs_a_because() {
    let mut store = EventStore::in_memory().unwrap();
    let mut rule = force_push_rule("to-report");
    rule.check = None;
    rule.tags = vec![TEETH_NOTE_TAG.to_string()];
    declare_tried(&mut store, &rule, &sealed(&rule, RecordedVerdict::Note));
    let mut report = rule.clone();
    report.kind = Kind::Report;
    report.bindings = vec![];
    report.tags = vec!["archived".to_string()];
    let baseline = rule.clone();
    let err = revise_because(&mut store, "s", "l", "a", &Item { bindings: vec![], tags: vec![], ..baseline.clone() }, &report, &rule, None)
        .unwrap_err();
    assert!(err.to_string().contains("takes the rule off the rule track exactly like a retract"), "{err}");
    revise_because(
        &mut store,
        "s",
        "l",
        "a",
        &Item { bindings: vec![], tags: vec![], ..baseline },
        &report,
        &rule,
        Some("the release branch this guarded is gone"),
    )
    .expect("with a because it lands");
    assert_eq!(show(&store, "to-report").unwrap().kind, Kind::Report);
}

/// R8.17 at the store: a refused write is one `GateRefused` by
/// `teeth-write` on the id - head-neutral, the item does not exist, and
/// only THOR's `teeth-write` actor may record one.
#[test]
fn a_refused_write_is_recorded_once_and_never_writes_the_item() {
    let mut store = EventStore::in_memory().unwrap();
    record_refused_write(&mut store, "s", SystemActor::new(TEETH_WRITE_ACTOR), "never-stored", "forcing", &["forbidden '--force'".to_string()], "the text")
        .unwrap();
    let events = store.get_events_by_entity("never-stored").unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, EventKind::GateRefused);
    assert_eq!(events[0].actor, TEETH_WRITE_ACTOR);
    let body: serde_json::Value = serde_json::from_str(&events[0].body).unwrap();
    assert_eq!(body["code"], "forcing");
    assert_eq!(body["id"], "never-stored");
    assert!(body["text_sha"].as_str().is_some_and(|h| !h.is_empty() && !h.contains("the text")));
    assert!(show(&store, "never-stored").is_err(), "the item does not exist");
    assert!(record_refused_write(&mut store, "s", SystemActor::new(ATTESTER_ACTOR), "x", "a4", &[], "t").is_err());
    // Stored later: its history has one fact write, the refusal is no head.
    let item = force_push_rule("never-stored");
    declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
    let heads = compute_head_sets(&store.get_events_by_entity("never-stored").unwrap());
    assert_eq!(heads["never-stored"].heads.len(), 1);
    assert_eq!(current_verdict(&store, "never-stored"), CurrentVerdict::RuleWired);
}

/// No write path emits the four retired labels any more: in production
/// code they are only ever read (compared), never pushed onto tags.
#[test]
fn no_write_path_emits_a_retired_teeth_label() {
    let root = workspace_root();
    let retired = [
        "TEETH_INFORMING_TAG",
        "TEETH_NOT_TRIED_TAG",
        "TEETH_REFUSES_LEGITIMATE_TAG",
        "TEETH_ANCHOR_COLLAPSED_TAG",
        "\"teeth:informing\"",
        "\"teeth:not-tried\"",
        "\"teeth:refuses-legitimate-use\"",
        "\"teeth:anchor-collapsed\"",
    ];
    let writes = [".push(", "vec![", ".insert(", ".extend(", "tags ="];
    let mut found = Vec::new();
    for (rel, text) in member_files(&root) {
        if rel.contains("/tests/") || rel.contains("/examples/") {
            continue;
        }
        for (n, line) in without_test_modules(&text).lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if retired.iter().any(|r| code.contains(r)) && writes.iter().any(|w| code.contains(w)) {
                found.push(format!("{rel}:{}", n + 1));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new(), "a retired label is written here");
}

/// No code reads the log's old `"check":{` needle (the tried-set that let
/// a reason count after a "real try"): a reason settles nothing now.
#[test]
fn no_code_reads_the_old_check_needle() {
    let root = workspace_root();
    let needles = ["\"\\\"check\\\":{\"", "ids_with_a_write_containing", "ids_whose_check_was_tried"];
    let mut found = Vec::new();
    for (rel, text) in member_files(&root) {
        if rel.contains("/tests/") || rel.contains("/examples/") {
            continue;
        }
        for (n, line) in without_test_modules(&text).lines().enumerate() {
            if needles.iter().any(|needle| line.contains(needle)) {
                found.push(format!("{rel}:{}", n + 1));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
}

// ------------------------------------------ old contains stock (Q24)

/// A rule bound to NOTES.md whose contains check keeps 'keep me' there,
/// while its text never names the literal - the old stock Q24 is about.
fn old_contains_rule(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "NOTES.md keeps its opening line.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "NOTES.md".to_string() }],
        severity: None,
        project: Some("demo".to_string()),
        tags: Vec::new(),
        expires: None,
        key: None,
        falsifier: Some("The opening line turns out not to matter.".to_string()),
        check: Some(Check::Contains { path: "NOTES.md".to_string(), literal: "keep me".to_string() }),
    }
}

/// `item` written straight into the log, the way an older build wrote it:
/// a created event first, a revise after that.
fn raw_write(store: &mut EventStore, item: &Item) -> Event {
    let body = canonical_body(item).unwrap();
    if store.get_events_by_entity(&item.id).unwrap().is_empty() {
        store.append_event("legacy", &item.id, "migration", EventKind::FactCreated, &item.id, None, &body).unwrap()
    } else {
        store.append_mutate_checked("legacy", &item.id, "migration", EventKind::FactRevised, &item.id, None, &body).unwrap()
    }
}

fn retest_actor() -> SystemActor {
    SystemActor::new(RETEST_ACTOR)
}

/// THE CUTOFF NEVER MOVES (Q24, 2): recorded once by THOR's retest; a
/// second call, a later raw record on the same id, or a record claiming a
/// point after its own place in the log changes nothing. If any of these
/// could move it, this test fails.
#[test]
fn the_a4_cutoff_is_recorded_once_and_never_moves() {
    let mut store = EventStore::in_memory().unwrap();
    assert_eq!(a4_cutoff(&store), None, "nothing is recorded until the retest records it");
    raw_write(&mut store, &old_contains_rule("a"));
    raw_write(&mut store, &old_contains_rule("b"));
    let last = prospective_a4_cutoff(&store).unwrap();
    assert_eq!(last, 2);
    assert_eq!(record_a4_cutoff(&mut store, retest_actor(), last).unwrap(), 2);
    assert_eq!(a4_cutoff(&store), Some(2));

    // Later writes, a second recording, and a raw later record on the id.
    raw_write(&mut store, &old_contains_rule("c"));
    let now = prospective_a4_cutoff(&store).unwrap();
    assert_eq!(record_a4_cutoff(&mut store, retest_actor(), now).unwrap(), 2);
    let later = serde_json::json!({ "cutoff_seq": 99, "why": "moved" }).to_string();
    store.append_event("x", "x", RETEST_ACTOR, EventKind::GateStoodAside, A4_CUTOFF_ID, None, &later).unwrap();
    assert_eq!(a4_cutoff(&store), Some(2), "only the first record is ever read");
    assert_eq!(store.get_events_by_entity(A4_CUTOFF_ID).unwrap().len(), 2, "the second call wrote nothing");

    // A first record can never claim a point after its own place.
    let mut other = EventStore::in_memory().unwrap();
    raw_write(&mut other, &old_contains_rule("a"));
    let future = serde_json::json!({ "cutoff_seq": 50 }).to_string();
    let at = other.append_event("x", "x", RETEST_ACTOR, EventKind::GateStoodAside, A4_CUTOFF_ID, None, &future).unwrap();
    assert_eq!(a4_cutoff(&other), Some(at.seq - 1));
}

/// Only THOR's retest records the cutoff or writes on its id; a cutoff
/// outside the log is refused.
#[test]
fn only_the_retest_records_the_a4_cutoff() {
    let mut store = EventStore::in_memory().unwrap();
    raw_write(&mut store, &old_contains_rule("a"));
    let err = record_a4_cutoff(&mut store, SystemActor::new(ATTESTER_ACTOR), 1).unwrap_err();
    assert!(err.to_string().contains("recorded by THOR's retest only"), "{err}");
    let err = record_a4_cutoff(&mut store, retest_actor(), 5).unwrap_err();
    assert!(err.to_string().contains("lies outside the log"), "{err}");
    let mut squatter = plain_note(A4_CUTOFF_ID);
    squatter.project = Some("demo".to_string());
    let err = declare(&mut store, "s", "l", "mcp", &squatter).unwrap_err();
    assert!(err.to_string().contains("THOR's own record of the A4 cutoff"), "{err}");
    assert_eq!(a4_cutoff(&store), None);
    assert_eq!(store.get_events_by_entity(A4_CUTOFF_ID).unwrap().len(), 0, "nothing written");
}

/// OLD STOCK is read from the whole log: the check stood at the cutoff,
/// with its text and anchors, and nothing changed any of the three since.
#[test]
fn old_contains_stock_reads_the_whole_log() {
    let stock = |store: &EventStore, id: &str, cutoff: i64| {
        old_contains_stock(&store.get_events_by_entity(id).unwrap(), cutoff)
    };
    let mut store = EventStore::in_memory().unwrap();
    let rule = old_contains_rule("old");
    let set = raw_write(&mut store, &rule);
    let mut tagged = rule.clone();
    tagged.tags.push("gotcha".to_string());
    raw_write(&mut store, &tagged);
    let cutoff = prospective_a4_cutoff(&store).unwrap();
    let mut tagged_after = tagged.clone();
    tagged_after.falsifier = Some("A reworded falsifier changes nothing tried.".to_string());
    raw_write(&mut store, &tagged_after);
    let got = stock(&store, "old", cutoff).expect("set before the cutoff and untouched since");
    assert_eq!((got.literal.as_str(), got.path.as_str(), got.set_at, got.cutoff), ("keep me", "NOTES.md", set.seq, cutoff));

    // The text changed after the cutoff: gone - and putting it back does
    // not bring it back.
    let mut reworded = tagged_after.clone();
    reworded.text = "NOTES.md keeps its first line.".to_string();
    raw_write(&mut store, &reworded);
    assert_eq!(stock(&store, "old", cutoff), None);
    raw_write(&mut store, &tagged_after);
    assert_eq!(stock(&store, "old", cutoff), None, "a revise that puts the text back does not undo the change");

    // Anchors and check alike.
    let mut store = EventStore::in_memory().unwrap();
    raw_write(&mut store, &rule);
    let cutoff = prospective_a4_cutoff(&store).unwrap();
    let mut rebound = rule.clone();
    rebound.bindings.push(Binding::Always);
    raw_write(&mut store, &rebound);
    assert_eq!(stock(&store, "old", cutoff), None, "a pin changes the anchors");
    let mut store = EventStore::in_memory().unwrap();
    raw_write(&mut store, &rule);
    let cutoff = prospective_a4_cutoff(&store).unwrap();
    let mut moved = rule.clone();
    moved.check = Some(Check::Contains { path: "NOTES.md".to_string(), literal: "keep me too".to_string() });
    raw_write(&mut store, &moved);
    assert_eq!(stock(&store, "old", cutoff), None);

    // A check attached after the cutoff, and a rule written after it.
    let mut store = EventStore::in_memory().unwrap();
    let mut bare = rule.clone();
    bare.check = None;
    raw_write(&mut store, &bare);
    let cutoff = prospective_a4_cutoff(&store).unwrap();
    raw_write(&mut store, &rule);
    assert_eq!(stock(&store, "old", cutoff), None, "a check attached after the cutoff is never old stock");
    raw_write(&mut store, &old_contains_rule("young"));
    assert_eq!(stock(&store, "young", cutoff), None);

    // Retracted after the cutoff.
    let mut store = EventStore::in_memory().unwrap();
    raw_write(&mut store, &rule);
    let cutoff = prospective_a4_cutoff(&store).unwrap();
    retract(&mut store, "s", "l", "a", "old", "gone", None).unwrap();
    assert_eq!(stock(&store, "old", cutoff), None);
}

/// No other check kind is ever old stock.
#[test]
fn no_other_check_kind_is_old_contains_stock() {
    let checks = [
        Check::Forbidden { literals: vec!["--mirr0r-zz".to_string()] },
        Check::Absent { path: "NOTES.md".to_string(), literal: "drop me".to_string() },
        Check::AbsentAll { path: "NOTES.md".to_string(), literals: vec!["drop me".to_string()] },
        Check::PathExists { path: "NOTES.md".to_string() },
        Check::Requires { when: "git tag".to_string(), required: vec!["-s".to_string()], exempt: Vec::new() },
    ];
    for check in checks {
        let mut store = EventStore::in_memory().unwrap();
        let mut rule = old_contains_rule("old");
        rule.check = Some(check.clone());
        raw_write(&mut store, &rule);
        let cutoff = prospective_a4_cutoff(&store).unwrap();
        assert_eq!(old_contains_stock(&store.get_events_by_entity("old").unwrap(), cutoff), None, "{check:?}");
    }
}

/// `rule`'s record as THOR's retest writes it for old stock, sealed.
fn old_stock_record(rule: &Item, mark: OldContainsStock) -> TrialRecord {
    let mut fields = trial_fields(rule, RecordedVerdict::RuleWired);
    fields.a4_old_stock = Some(mark);
    TrialRecord::seal(fields)
}

/// THE MARK IS THOR'S (Q24, 3): a record carrying it is refused from a
/// declare, and from every writer of a revise but THOR's retest - nothing
/// is written. Only the retest's own write lands.
#[test]
fn a_record_carrying_the_old_stock_mark_is_refused_from_every_writer_but_the_retest() {
    let mut store = EventStore::in_memory().unwrap();
    let rule = old_contains_rule("old");
    raw_write(&mut store, &rule);
    let cutoff = prospective_a4_cutoff(&store).unwrap();
    let mark = old_contains_stock(&store.get_events_by_entity("old").unwrap(), cutoff).unwrap();
    let record = old_stock_record(&rule, mark.clone());
    let before = store.get_all_events().unwrap().len();

    // A new rule is never old stock, even one whose text names its literal.
    let mut named = old_contains_rule("new");
    named.text = "NOTES.md keeps `keep me`.".to_string();
    let err = declare_in_scoped(&mut store, "s", "l", "mcp", &named, None, None, Some(&record), None).unwrap_err();
    assert!(err.to_string().contains("only THOR's retest writes that mark"), "{err}");
    for actor in [WriteActor::Named("mcp"), WriteActor::System(SystemActor::new("teeth-eval"))] {
        let err = revise_tried_scoped(&mut store, "s", "l", actor, &rule, &rule, &rule, None, None, Some(&record), None, None).unwrap_err();
        assert!(err.to_string().contains("only THOR's retest writes that mark"), "{err}");
    }
    assert_eq!(store.get_all_events().unwrap().len(), before, "nothing written");

    record_a4_cutoff(&mut store, retest_actor(), cutoff).unwrap();
    revise_tried_scoped(&mut store, "retest", "old", retest_actor(), &rule, &rule, &rule, None, None, Some(&record), None, None)
        .expect("THOR's retest writes its own mark");
    assert_eq!(current_verdict(&store, "old"), CurrentVerdict::RuleWired);
    let log = history(&store, "old").unwrap();
    assert_eq!(log.last().unwrap().a4_old_stock.as_ref(), Some(&mark), "the step shows the fragment it guards");
}

/// THE MARK COUNTS ONLY WHILE THE LOG BEARS IT OUT (Q24, 4): a tags-only
/// revise keeps it; a revise of the text ends it for good, even one that
/// carries no record and a later one that puts the text back; and with no
/// recorded cutoff it never counts.
#[test]
fn the_old_stock_mark_counts_only_while_the_log_bears_it_out() {
    let mut store = EventStore::in_memory().unwrap();
    let rule = old_contains_rule("old");
    raw_write(&mut store, &rule);
    let cutoff = prospective_a4_cutoff(&store).unwrap();
    let mark = old_contains_stock(&store.get_events_by_entity("old").unwrap(), cutoff).unwrap();
    let record = old_stock_record(&rule, mark);

    // No cutoff recorded: the mark alone counts for nothing.
    let mut unrecorded = EventStore::in_memory().unwrap();
    raw_write(&mut unrecorded, &rule);
    let body = body_with_trial(&canonical_body(&rule).unwrap(), &record).unwrap();
    unrecorded.append_mutate_checked("retest", "old", RETEST_ACTOR, EventKind::FactRevised, "old", None, &body).unwrap();
    assert!(matches!(current_verdict(&unrecorded, "old"), CurrentVerdict::Undecided { why } if why.starts_with("A4: 'keep me'")));

    record_a4_cutoff(&mut store, retest_actor(), cutoff).unwrap();
    revise_tried_scoped(&mut store, "retest", "old", retest_actor(), &rule, &rule, &rule, None, None, Some(&record), None, None).unwrap();
    assert_eq!(current_verdict(&store, "old"), CurrentVerdict::RuleWired);

    let mut tagged = rule.clone();
    tagged.tags.push("gotcha".to_string());
    revise(&mut store, "s", "l", "a", &rule, &tagged).unwrap();
    assert_eq!(current_verdict(&store, "old"), CurrentVerdict::RuleWired, "a tags-only revise keeps it");

    let mut reworded = tagged.clone();
    reworded.text = "NOTES.md keeps its first line.".to_string();
    raw_write(&mut store, &reworded);
    assert!(matches!(current_verdict(&store, "old"), CurrentVerdict::Undecided { .. }));
    raw_write(&mut store, &tagged);
    assert!(
        matches!(current_verdict(&store, "old"), CurrentVerdict::Undecided { why } if why.starts_with("A4: 'keep me'")),
        "the old record matches the text again, and still counts for nothing"
    );
}
