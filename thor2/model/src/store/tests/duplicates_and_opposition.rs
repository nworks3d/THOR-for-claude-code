use super::*;

// ---------------------------------------------------- near-duplicate check
//
// Why: storing a second near-identical copy of a
// fact is not stopped only by a tool description telling the caller
// to search first - a convention, not a mechanism, and one that has been
// observed failing: a caller told a rule already existed stored a second
// copy of it anyway. Each test below is named after the exact failure
// mode it pins shut.

#[test]
fn declare_refuses_an_exact_duplicate_and_names_the_existing_id() {
    let mut store = EventStore::in_memory().unwrap();
    let first = sample_with("first-item", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = sample_with("second-item", "the config lives in config/app.toml");
    let err = declare(&mut store, "s1", "l1", "test", &second).unwrap_err();
    match err {
        WriteError::Refused(r) => {
            assert!(
                r.problem.contains("first-item") || r.fix.contains("first-item"),
                "the refusal must name the existing item's id, got: {r}"
            );
            assert!(
                r.fix.to_lowercase().contains("revise"),
                "the refusal must say to revise the existing item instead: {r}"
            );
        }
        other => panic!("expected a Refused error for an exact duplicate, got {other:?}"),
    }
}

#[test]
fn a_refused_duplicate_appends_nothing_to_the_log() {
    let mut store = EventStore::in_memory().unwrap();
    let first = sample_with("first-item", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();
    let before = store.get_all_events().unwrap().len();

    let second = sample_with("second-item", "the config lives in config/app.toml");
    let err = declare(&mut store, "s1", "l1", "test", &second).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)));

    let after = store.get_all_events().unwrap().len();
    assert_eq!(before, after, "a refused near-duplicate must append nothing to the log");
    assert!(
        matches!(show(&store, &second.id), Err(ReadError::NotFound(_))),
        "the refused item must not be readable either - nothing was ever written for it"
    );
}

#[test]
fn a_paraphrase_with_high_word_overlap_is_refused_as_a_near_duplicate() {
    // Not an identical normalised string (the last word differs), but the
    // word-set overlap is well past the threshold - proves the Jaccard
    // path refuses on its own, not just the exact-text-match path.
    let mut store = EventStore::in_memory().unwrap();
    let first =
        sample_with("first-item", "never force-push to the main branch under any circumstance");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second =
        sample_with("second-item", "never force-push to the main branch under any circumstances");
    let err = declare(&mut store, "s1", "l1", "test", &second).unwrap_err();
    assert!(
        matches!(err, WriteError::Refused(_)),
        "a high-overlap paraphrase must be refused too, got {err:?}"
    );
}

/// One name apart and bound to another place: another rule, not the same one told twice.
/// The same pair on the same binding is still refused.
#[test]
fn the_same_rule_written_for_another_place_is_accepted() {
    let on = |id: &str, host: &str| {
        let mut item = sample_with(id, &format!("never restart the queue on {host} without draining it first, a restart drops every job that is running"));
        item.bindings = vec![Binding::Target { kind: TargetKind::Host, value: format!("{host}.example.internal") }];
        item
    };
    let mut store = EventStore::in_memory().unwrap();
    declare(&mut store, "s1", "l1", "test", &on("drain-api", "api")).unwrap();
    declare(&mut store, "s1", "l1", "test", &on("drain-worker", "worker")).expect("the same rule for another host is another rule");

    let mut same_place = on("drain-api-again", "api");
    same_place.text = same_place.text.replace("api", "api1");
    let err = declare(&mut store, "s1", "l1", "test", &same_place).unwrap_err();
    assert!(matches!(err, WriteError::Refused(_)), "one word apart on the SAME binding is still a near-duplicate: {err:?}");
}

#[test]
fn a_genuinely_different_fact_of_the_same_kind_is_accepted() {
    let mut store = EventStore::in_memory().unwrap();
    let first = sample_with("first-item", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = sample_with("second-item", "never force-push to the main branch");
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("a genuinely different fact of the same kind must not be refused");
}

/// The defect this guards against, and it is this check working against
/// its own purpose. Two repositories can genuinely need the same rule -
/// the same licence wording, the same release step. Comparing across every
/// project meant the second one could not have it, and the only shape that
/// satisfied both was ONE GLOBAL fact, which then fires in every project on
/// the machine. with a licence rule that was global and
/// therefore fired on a GPLv3 repository claiming it was non-commercial.
#[test]
fn the_same_rule_is_accepted_in_a_different_project() {
    let mut store = EventStore::in_memory().unwrap();
    let mut first = sample_with("licence-a", "never call this project free and open-source");
    first.project = Some("project-a".to_string());
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = sample_with("licence-b", "never call this project free and open-source");
    second.project = Some("project-b".to_string());
    declare(&mut store, "s1", "l1", "test", &second).expect(
        "the same constraint in a DIFFERENT project is not a second copy - refusing it \
         leaves one global fact as the only option, which is the defect",
    );
}

#[test]
fn the_same_rule_twice_in_one_project_is_still_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let mut first = sample_with("licence-a", "never call this project free and open-source");
    first.project = Some("project-a".to_string());
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = sample_with("licence-b", "never call this project free and open-source");
    second.project = Some("project-a".to_string());
    assert!(
        matches!(declare(&mut store, "s1", "l1", "test", &second), Err(WriteError::Refused(_))),
        "within ONE project the duplicate check must still bite"
    );
}

/// A global item already fires inside every project, so a scoped copy of
/// it really is a second copy of something already being served there.
/// Skipping this pairing would let the store fill with per-project echoes
/// of one global rule.
#[test]
fn a_scoped_copy_of_a_global_rule_is_still_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let mut global = sample_with("global-rule", "never call this project free and open-source");
    global.project = None;
    declare(&mut store, "s1", "l1", "test", &global).unwrap();

    let mut scoped = sample_with("scoped-rule", "never call this project free and open-source");
    scoped.project = Some("project-a".to_string());
    assert!(
        matches!(declare(&mut store, "s1", "l1", "test", &scoped), Err(WriteError::Refused(_))),
        "a global rule already fires here, so a scoped copy is a second copy"
    );
}

#[test]
fn the_same_text_under_a_different_kind_is_accepted() {
    let mut store = EventStore::in_memory().unwrap();
    let first = sample_with("first-item", "the config lives in config/app.toml");
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = sample_with("second-item", "the config lives in config/app.toml");
    second.kind = Kind::Chunk;
    second.bindings = vec![]; // archive kinds may carry no binding (gate ground 3)
    second.falsifier = None; // only Rule/Orientation require one (gate ground 10)
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("identical text under a DIFFERENT kind must not be refused as a near-duplicate");
}

// --------------------------------------------- GROUND 29: check_opposition
//
// Deliberately DISTINCT text between the two sides of every pair below,
// the same reason the capacity tests further down use `DISTINCT`: the
// near-duplicate check (above) runs BEFORE this ground in `declare`, so a
// near-identical pair would be refused for the wrong reason and quietly
// test nothing about opposition at all.

/// A minimal, otherwise-valid Rule carrying (or not carrying) `check` -
/// built fresh for this section rather than reusing `sample_with`, whose
/// own default text is close enough between any two calls to trip the
/// near-duplicate check first (see this section's own banner comment).
fn opposable(id: &str, text: &str, check: Option<Check>) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Always],
        severity: Some(Severity::Costly),
        project: Some("thor2".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(format!("{text} turns out to be false")),
        check,
    }
}

/// THE GROUND ITSELF: `Contains` and `Absent` on the exact same literal,
/// in the exact same file, can never both hold - refused, and the
/// refusal names the rival by id and quotes its own text.
#[test]
fn declare_refuses_a_direct_opposition_and_names_the_rival() {
    let mut store = EventStore::in_memory().unwrap();
    let first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = opposable(
        "license-must-not-say-gpl",
        "the license file must never mention GPLv3",
        Some(Check::Absent { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    let err = declare(&mut store, "s1", "l1", "test", &second).unwrap_err();
    match err {
        WriteError::Refused(r) => {
            assert!(r.problem.contains("license-says-gpl"), "the refusal must name the rival's id, got: {r}");
            assert!(
                r.problem.contains("the license file must say GPLv3"),
                "the refusal must quote the rival's own text, got: {r}"
            );
            assert!(
                r.fix.to_lowercase().contains("correct one of the two"),
                "the refusal must say to correct one of the two rather than store both, got: {r}"
            );
        }
        other => panic!("expected a Refused error for a direct opposition, got {other:?}"),
    }
    assert!(
        matches!(show(&store, &second.id), Err(ReadError::NotFound(_))),
        "a refused opposition must write nothing"
    );
}

/// The same file, but a DIFFERENT literal: both checks can hold at once
/// (the license file can perfectly well mention GPLv3 and never mention
/// MIT), so this is not an opposition at all and must be stored.
#[test]
fn a_same_file_pair_that_is_not_an_opposition_is_stored() {
    let mut store = EventStore::in_memory().unwrap();
    let first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = opposable(
        "license-must-not-say-mit",
        "the license file must never mention the MIT license",
        Some(Check::Absent { path: "LICENSE".to_string(), literal: "MIT".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("a same-file pair on different literals is not an opposition and must be stored");
}

/// A note with no check at all can never be in opposition with anything,
/// however loud its text is about the same file a rival's check anchors.
#[test]
fn a_note_without_a_check_is_unaffected() {
    let mut store = EventStore::in_memory().unwrap();
    let first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    // Severity dropped to `HouseStyle` (never Costly/Irreversible) so
    // this exercises ONLY the fact under test - GROUND 29 - and not
    // GROUND 11's own, unrelated demand that a HEAVY rule with no check
    // carry a reasoned `no-literal` tag instead.
    let mut second =
        opposable("license-note", "the license choice was made deliberately, see the project README", None);
    second.severity = Some(Severity::HouseStyle);
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("an item with no check at all can never be in opposition with anything");
}

/// The exact same literal, opposite polarity - but a DIFFERENT file, so
/// the two are not about the same fact at all and this ground must stay
/// silent.
#[test]
fn the_refusal_does_not_fire_for_a_pair_on_different_files() {
    let mut store = EventStore::in_memory().unwrap();
    let first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let second = opposable(
        "readme-must-not-say-gpl",
        "the README must never mention GPLv3",
        Some(Check::Absent { path: "README.md".to_string(), literal: "GPLv3".to_string() }),
    );
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("an opposition on a DIFFERENT file must never be refused");
}

/// PROJECT SCOPING, the same rule `unsettled_neighbours` already
/// established and `find_opposing_check`'s own doc comment explains: a
/// path is only unique WITHIN a project, so an opposition across two
/// DIFFERENT projects' own copies of a same-named file is not a real
/// conflict - each checkout has its own file.
#[test]
fn a_direct_opposition_in_a_different_project_is_not_refused() {
    let mut store = EventStore::in_memory().unwrap();
    let mut first = opposable(
        "license-says-gpl",
        "the license file must say GPLv3",
        Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    first.project = Some("project-a".to_string());
    declare(&mut store, "s1", "l1", "test", &first).unwrap();

    let mut second = opposable(
        "license-must-not-say-gpl",
        "the license file must never mention GPLv3",
        Some(Check::Absent { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }),
    );
    second.project = Some("project-b".to_string());
    declare(&mut store, "s1", "l1", "test", &second)
        .expect("the same path in a DIFFERENT project names a different real file, not an opposition");
}
