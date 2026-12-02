use super::*;

/// Whether changing `item` with `change` changes its fingerprint.
fn fingerprint_moves(change: impl Fn(&mut Item)) -> bool {
    let base = force_push_rule("fp");
    let mut other = base.clone();
    change(&mut other);
    assert_ne!(base, other, "the change must change the item");
    fingerprint(&base) != fingerprint(&other)
}

#[test]
fn the_fingerprint_changes_with_the_kind() {
    assert!(fingerprint_moves(|i| i.kind = Kind::Orientation));
}

#[test]
fn the_fingerprint_changes_with_the_text() {
    assert!(fingerprint_moves(|i| i.text = "Never run `git push --force` on the main branch.".to_string()));
}

#[test]
fn the_fingerprint_changes_with_the_bindings() {
    assert!(fingerprint_moves(|i| i.bindings.push(Binding::Moment(Action::Push))));
    assert!(fingerprint_moves(|i| {
        i.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git pull".to_string() }]
    }));
}

#[test]
fn the_fingerprint_changes_with_the_check() {
    assert!(fingerprint_moves(|i| i.check = Some(Check::Forbidden { literals: vec!["--mirror".to_string()] })));
    assert!(fingerprint_moves(|i| i.check = None));
}

#[test]
fn the_fingerprint_changes_with_the_project() {
    assert!(fingerprint_moves(|i| i.project = Some("other".to_string())));
    assert!(fingerprint_moves(|i| i.project = None));
}

#[test]
fn the_fingerprint_changes_with_the_severity() {
    assert!(fingerprint_moves(|i| i.severity = Some(Severity::Irreversible)));
}

#[test]
fn the_fingerprint_ignores_the_tags() {
    assert!(!fingerprint_moves(|i| i.tags = vec![TEETH_PROVEN_TAG.to_string(), "no-literal:a fixture reason".to_string()]));
}

#[test]
fn the_fingerprint_ignores_the_falsifier() {
    assert!(!fingerprint_moves(|i| i.falsifier = Some("Another falsifier entirely.".to_string())));
}

#[test]
fn the_fingerprint_ignores_the_expiry() {
    assert!(!fingerprint_moves(|i| i.expires = Some("2030-01-01".to_string())));
}

#[test]
fn the_fingerprint_ignores_the_key() {
    assert!(!fingerprint_moves(|i| i.key = Some("force-push".to_string())));
}

#[test]
fn the_fingerprint_reads_the_project_the_way_a_write_stores_it() {
    let mut global = force_push_rule("fp");
    global.project = None;
    let mut spelled = global.clone();
    spelled.project = Some("global".to_string());
    assert_eq!(fingerprint(&global), fingerprint(&spelled), "'global' is stored as no project at all");
}

#[test]
fn a_trial_record_rides_in_the_event_body_and_reads_back_unchanged() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("splice");
    let trial = sealed(&item, RecordedVerdict::RuleWired);
    let event = declare_tried(&mut store, &item, &trial);
    let canonical = canonical_body(&item).unwrap();
    let record = serde_json::to_string(&trial).unwrap();
    assert_eq!(event.body, format!("{},\"teeth_trial\":{record}}}", &canonical[..canonical.len() - 1]));
    assert!(record.starts_with("{\"v\":1,\"fingerprint\":\""), "the record keeps its field order: {record}");
    assert_eq!(parse_body(&event.body).unwrap(), item, "the item reads exactly as before");
    assert_eq!(show(&store, "splice").unwrap(), item);
    assert_eq!(trial_of(&event), Ok(Some(trial)));

    // Green: an event written without a record carries none.
    let plain = declare(&mut store, "s", "l", "a", &plain_note("no-record")).unwrap();
    assert_eq!(trial_of(&plain), Ok(None));
    assert!(!plain.body.contains("teeth_trial"));
}

#[test]
fn the_trial_record_follows_because_in_the_body() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("ordered");
    declare(&mut store, "s", "l", "a", &item).unwrap();
    let mut updated = item.clone();
    updated.check = Some(Check::Forbidden { literals: vec!["--force".to_string(), "-f".to_string()] });
    updated.text = "Never run `git push --force` or `git push -f` on main.".to_string();
    let trial = sealed(&updated, RecordedVerdict::RuleWired);
    let event = revise_tried_scoped(
        &mut store,
        "s",
        "l",
        "a",
        &item,
        &updated,
        &item,
        Some("the short flag does the same"),
        None,
        Some(&trial),
        None,
        None,
    )
    .unwrap();
    let because = event.body.find(",\"because\":").expect("because is on the body");
    let record = event.body.find(",\"teeth_trial\":").expect("the record is on the body");
    assert!(because < record, "because first, then the record: {}", event.body);
    assert!(event.body.ends_with(&format!(",\"teeth_trial\":{}}}", serde_json::to_string(&trial).unwrap())));
    assert_eq!(history(&store, "ordered").unwrap()[1].because.as_deref(), Some("the short flag does the same"));
    assert_eq!(trial_of(&event), Ok(Some(trial)));
    assert_eq!(show(&store, "ordered").unwrap(), updated);
}

/// An older binary reads a body through the very same `parse_body`: a
/// plain `Item` deserialize with no `deny_unknown_fields`, so the extra
/// key is skipped. Proven on the exact bytes a write produces.
#[test]
fn an_old_binary_parse_body_reads_a_body_carrying_teeth_trial_unchanged() {
    let item = force_push_rule("old-reader");
    let body = body_with_trial(&canonical_body(&item).unwrap(), &sealed(&item, RecordedVerdict::RuleWired)).unwrap();
    assert_eq!(parse_body(&body).unwrap(), item);
    let because = body_with_because(&item, "a reason").unwrap();
    let both = body_with_trial(&because, &sealed(&item, RecordedVerdict::Note)).unwrap();
    assert_eq!(parse_body(&both).unwrap(), item);
    assert_eq!(because_reason(&both).as_deref(), Some("a reason"));
}

#[test]
fn a_record_this_build_cannot_read_is_unreadable_never_absent() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("unreadable");
    let canonical = canonical_body(&item).unwrap();
    let open = &canonical[..canonical.len() - 1];
    let newer = store
        .append_event("s", "l", "a", EventKind::FactCreated, "v2", None, &format!("{open},\"teeth_trial\":{{\"v\":2}}}}"))
        .unwrap();
    let err = trial_of(&newer).unwrap_err();
    assert!(err.contains("is version 2, and this THOR reads version 1 only"), "{err}");
    let broken = store
        .append_event(
            "s",
            "l",
            "a",
            EventKind::FactCreated,
            "broken",
            None,
            &format!("{open},\"teeth_trial\":{{\"v\":1,\"fingerprint\":\"x\"}}}}"),
        )
        .unwrap();
    assert!(trial_of(&broken).unwrap_err().contains("does not read"));
    let prose = store.append_event("s", "l", "a", EventKind::FactCreated, "prose", None, "a 1.0 prose body").unwrap();
    assert_eq!(trial_of(&prose), Ok(None));
    assert_eq!(
        current_verdict(&store, "v2"),
        undecided(&format!(
            "its trial record at log seq {} is version 2, and this THOR reads version 1 only",
            newer.seq
        ))
    );
}

#[test]
fn g6_2_a_record_counts_only_while_its_fingerprint_equals_the_heads() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("cv");
    declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
    assert_eq!(current_verdict(&store, "cv"), CurrentVerdict::RuleWired);

    // A text change written the way a bin writes it: no trial.
    let mut changed = item.clone();
    changed.text = "Never run `git push --force` on the main branch.".to_string();
    revise(&mut store, "s", "l", "a", &item, &changed).unwrap();
    assert_eq!(current_verdict(&store, "cv"), undecided("its text changed after its last trial"));

    // Back to exactly what was tried: the last trial matches again.
    revise(&mut store, "s", "l", "a", &changed, &item).unwrap();
    assert_eq!(current_verdict(&store, "cv"), CurrentVerdict::RuleWired);
}

#[test]
fn g6_2_a_reason_tag_never_changes_the_verdict() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("tagged");
    declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
    let mut tagged = item.clone();
    tagged.tags = vec![TEETH_PROVEN_TAG.to_string(), "gotcha".to_string()];
    // The store refuses the label outright (K16)...
    let err = revise(&mut store, "s", "l", "a", &item, &tagged).unwrap_err();
    assert!(err.to_string().contains("which only THOR's own trial writes"), "{err}");
    // ...and a label an older binary wrote changes nothing either.
    legacy_revise(&mut store, &tagged);
    assert_eq!(current_verdict(&store, "tagged"), CurrentVerdict::RuleWired, "a proven label is only a label");

    let note = plain_note("tagged-note");
    declare_tried(&mut store, &note, &sealed(&note, RecordedVerdict::Note));
    let mut reasoned = note.clone();
    reasoned.tags = vec![format!("{NO_LITERAL_REASON_PREFIX}a commit subject leaves no fixed text"), TEETH_WIRED_TAG.to_string()];
    legacy_revise(&mut store, &reasoned);
    assert_eq!(current_verdict(&store, "tagged-note"), CurrentVerdict::Note);

    // Red: the same tags on an item never tried settle nothing.
    let mut store = EventStore::in_memory().unwrap();
    let mut never = force_push_rule("never-tried");
    never.tags = vec![TEETH_PROVEN_TAG.to_string()];
    legacy(&mut store, &never);
    assert_eq!(
        current_verdict(&store, "never-tried"),
        undecided("it has never been tried - there is no trial record on its log")
    );
}

#[test]
fn the_verdict_names_every_field_that_changed_since_the_trial() {
    type Change = Box<dyn Fn(&mut Item)>;
    let cases: Vec<(&str, Change, &str)> = vec![
        ("k", Box::new(|i: &mut Item| i.kind = Kind::Orientation), "its kind changed after its last trial"),
        (
            "b",
            Box::new(|i: &mut Item| i.bindings.push(Binding::Moment(Action::Push))),
            "its anchors changed after its last trial",
        ),
        ("p", Box::new(|i: &mut Item| i.project = Some("other".to_string())), "its project changed after its last trial"),
        (
            "cs",
            Box::new(|i: &mut Item| {
                i.check = Some(Check::Forbidden { literals: vec!["--force".to_string(), "main".to_string()] });
                i.severity = Some(Severity::Costly);
            }),
            "its check and severity changed after its last trial",
        ),
    ];
    for (id, change, why) in cases {
        let mut store = EventStore::in_memory().unwrap();
        let item = force_push_rule(id);
        declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
        let mut changed = item.clone();
        change(&mut changed);
        // Raw, as an older binary could have written it: the write gate's
        // own view of the change is not what is under test here.
        let body = canonical_body(&changed).unwrap();
        store.append_mutate_checked("s", "l", "a", EventKind::FactRevised, id, None, &body).unwrap();
        assert_eq!(current_verdict(&store, id), undecided(why), "{id}");
    }
}

#[test]
fn the_last_trial_decides_never_an_older_matching_one() {
    let mut store = EventStore::in_memory().unwrap();
    let first = force_push_rule("last");
    declare_tried(&mut store, &first, &sealed(&first, RecordedVerdict::RuleWired));
    let mut second = first.clone();
    second.text = "Never run `git push --force` on main or release.".to_string();
    let trial = sealed(&second, RecordedVerdict::RuleWired);
    revise_tried_scoped(&mut store, "s", "l", "a", &first, &second, &first, None, None, Some(&trial), None, None).unwrap();
    assert_eq!(current_verdict(&store, "last"), CurrentVerdict::RuleWired);
    // Back to the first text without a trial: the first record matches it,
    // but the LAST trial was of the second text.
    revise(&mut store, "s", "l", "a", &second, &first).unwrap();
    assert_eq!(current_verdict(&store, "last"), undecided("its text changed after its last trial"));
}

#[test]
fn a_proven_verdict_needs_evidence() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("proven");
    let mut fields = trial_fields(&item, RecordedVerdict::RuleProven);
    fields.evidence = vec![TrialEvidence::FieldRefusal { seq: 7 }];
    declare_tried(&mut store, &item, &TrialRecord::seal(fields));
    assert_eq!(current_verdict(&store, "proven"), CurrentVerdict::RuleProven);

    let mut store = EventStore::in_memory().unwrap();
    let bare = force_push_rule("proven-bare");
    declare_tried(&mut store, &bare, &sealed(&bare, RecordedVerdict::RuleProven));
    assert_eq!(current_verdict(&store, "proven-bare"), CurrentVerdict::RuleWired, "no evidence, no proof");
}

#[test]
fn k23_an_a4_failure_keeps_the_verdict_undecided() {
    let mut store = EventStore::in_memory().unwrap();
    let mut item = force_push_rule("a4");
    item.check = Some(Check::Forbidden { literals: vec!["--force".to_string(), "zqxj-never-typed".to_string()] });
    let trial = sealed(&item, RecordedVerdict::RuleWired);
    assert_eq!(trial.fields().a4, vec!["zqxj-never-typed".to_string()]);
    // The gate refuses to write it...
    let err = declare_in_scoped(&mut store, "s", "l", "a", &item, None, None, Some(&trial), None).unwrap_err();
    assert!(err.to_string().contains("not named anywhere in the rule's own text"), "{err}");
    // ...and a record like it on the log (an older write) reads undecided.
    legacy_tried(&mut store, &item, &trial);
    assert_eq!(
        current_verdict(&store, "a4"),
        undecided(
            "A4: 'zqxj-never-typed' is not named in the text - revise the text to name it, or clear the check with a \
             because"
        )
    );
    // Green: the same rule whose text names both.
    let mut named = item.clone();
    named.id = "a4-named".to_string();
    named.text = "Never run `git push --force` on main, and never zqxj-never-typed.".to_string();
    declare_tried(&mut store, &named, &sealed(&named, RecordedVerdict::RuleWired));
    assert_eq!(current_verdict(&store, "a4-named"), CurrentVerdict::RuleWired);
}

#[test]
fn a_record_that_contradicts_its_item_is_undecided() {
    let mut store = EventStore::in_memory().unwrap();
    let checked = force_push_rule("note-with-check");
    declare_tried(&mut store, &checked, &sealed(&checked, RecordedVerdict::Note));
    assert_eq!(
        current_verdict(&store, "note-with-check"),
        undecided("its last trial made it a note, yet it carries a check - a note carries none")
    );
    let bare = plain_note("rule-without-check");
    declare_tried(&mut store, &bare, &sealed(&bare, RecordedVerdict::RuleWired));
    assert_eq!(
        current_verdict(&store, "rule-without-check"),
        undecided("its last trial put it on the rule track, yet it carries no check")
    );
    let mut store = EventStore::in_memory().unwrap();
    let note = plain_note("a-real-note");
    declare_tried(&mut store, &note, &sealed(&note, RecordedVerdict::Note));
    assert_eq!(current_verdict(&store, "a-real-note"), CurrentVerdict::Note);
}

#[test]
fn no_item_a_retracted_or_diverged_one_and_a_report_are_undecided() {
    let mut store = EventStore::in_memory().unwrap();
    assert_eq!(current_verdict(&store, "nothing"), undecided("there is no item 'nothing'"));

    let gone = force_push_rule("gone");
    declare_tried(&mut store, &gone, &sealed(&gone, RecordedVerdict::RuleWired));
    let mut kept = force_push_rule("gone-kept");
    kept.text = "Do not push to main with `--force` ever.".to_string();
    declare_tried(&mut store, &kept, &sealed(&kept, RecordedVerdict::RuleWired));
    retract(&mut store, "s", "l", "a", "gone", "a fixture retraction of the git push rule, kept in 'gone-kept'", None).unwrap();
    assert_eq!(current_verdict(&store, "gone"), undecided("it was retracted"));

    let split = force_push_rule("split");
    declare_tried(&mut store, &split, &sealed(&split, RecordedVerdict::RuleWired));
    let body = canonical_body(&split).unwrap();
    store.append_event("s", "l", "a", EventKind::FactRevised, "split", None, &body).unwrap();
    assert_eq!(current_verdict(&store, "split"), undecided("its log has 2 heads - resolve it first"));

    let mut report = plain_note("a-report");
    report.kind = Kind::Report;
    report.bindings = Vec::new();
    report.tags = vec!["a-report".to_string()];
    declare(&mut store, "s", "l", "a", &report).unwrap();
    assert_eq!(
        current_verdict(&store, "a-report"),
        undecided("a report is never tried - only a rule or an orientation carries a verdict")
    );
}

#[test]
fn r6_2_a_revise_citing_a_head_that_moved_is_refused_and_appends_nothing() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("cas");
    let first = declare(&mut store, "s", "l", "a", &item).unwrap();
    let mut moved = item.clone();
    moved.text = "Never run `git push --force` on main or release.".to_string();
    revise(&mut store, "s", "l", "a", &item, &moved).unwrap();
    let count = store.get_all_events().unwrap().len();

    let mut tried = moved.clone();
    tried.text = "Never run `git push --force` on any shared branch.".to_string();
    let trial = sealed(&tried, RecordedVerdict::RuleWired);
    let err = revise_tried_scoped(
        &mut store,
        "s",
        "l",
        "a",
        &moved,
        &tried,
        &moved,
        None,
        None,
        Some(&trial),
        Some(&first.this_hash),
        None,
    )
    .unwrap_err();
    assert!(
        matches!(&err, WriteError::Store(e) if e.to_string().contains("parent_rev is not a current head")),
        "{err}"
    );
    assert_eq!(store.get_all_events().unwrap().len(), count, "a refused write appends nothing");
    assert_eq!(show(&store, "cas").unwrap(), moved);
}

#[test]
fn g6_5_a_revise_citing_the_current_head_lands() {
    let mut store = EventStore::in_memory().unwrap();
    let item = force_push_rule("cas-ok");
    let head = declare(&mut store, "s", "l", "a", &item).unwrap();
    let mut tried = item.clone();
    tried.text = "Never run `git push --force` on any shared branch.".to_string();
    let trial = sealed(&tried, RecordedVerdict::RuleWired);
    let event = revise_tried_scoped(
        &mut store,
        "s",
        "l",
        "a",
        &item,
        &tried,
        &item,
        None,
        None,
        Some(&trial),
        Some(&head.this_hash),
        None,
    )
    .unwrap();
    assert_eq!(event.parent_rev.as_deref(), Some(head.this_hash.as_str()));
    assert_eq!(show(&store, "cas-ok").unwrap(), tried);
    assert_eq!(current_verdict(&store, "cas-ok"), CurrentVerdict::RuleWired);
}

#[test]
fn the_note_tag_is_a_teeth_tag() {
    assert_eq!(TEETH_NOTE_TAG, "teeth:note");
    assert!(TEETH_NOTE_TAG.starts_with(TEETH_TAG_PREFIX));
}
