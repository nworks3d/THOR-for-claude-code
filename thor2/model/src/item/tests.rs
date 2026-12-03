use super::*;

fn sample_rule() -> Item {
    Item {
        id: "test-rule-1".to_string(),
        kind: Kind::Rule,
        text: "never force-push to main".to_string(),
        bindings: vec![Binding::Moment(Action::Push), Binding::Always],
        severity: Some(Severity::Irreversible),
        project: Some("thor2".to_string()),
        tags: vec!["git".to_string(), "safety".to_string()],
        expires: None,
        key: None,
        falsifier: Some("a force-push to main lands with no incident and no revert needed".to_string()),
        check: None,
    }
}

fn sample_lookup() -> Item {
    Item {
        id: "test-lookup-1".to_string(),
        kind: Kind::Lookup,
        text: "the release checklist lives in RELEASE.md".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "RELEASE.md".to_string() }],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: Some("release-checklist".to_string()),
        falsifier: None,
        check: None,
    }
}

fn sample_chunk() -> Item {
    Item {
        id: "test-chunk-1".to_string(),
        kind: Kind::Chunk,
        text: "fn add(a: i32, b: i32) -> i32 { a + b }".to_string(),
        bindings: vec![],
        severity: None,
        project: Some("example-repo".to_string()),
        tags: vec!["rust".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

/// A lookup with every field a lookup can carry populated: the one kind that can hold bindings
/// and a key together (`expires` stays `None`, since only a Report may expire and a Report
/// carries neither bindings nor a key). Its serialised bytes are pinned in the golden tests.
fn golden_lookup() -> Item {
    Item {
        id: "golden-lookup-1".to_string(),
        kind: Kind::Lookup,
        text: "the release checklist lives in RELEASE.md".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: "RELEASE.md".to_string() }],
        severity: Some(Severity::HouseStyle),
        project: Some("thor2".to_string()),
        tags: vec!["release".to_string(), "process".to_string()],
        expires: None,
        key: Some("release-checklist".to_string()),
        falsifier: Some("the release checklist moves out of RELEASE.md".to_string()),
        check: None,
    }
}

#[test]
fn canonical_json_round_trips_a_rule() {
    let item = sample_rule();
    let json = serde_json::to_string(&item).unwrap();
    let back: Item = serde_json::from_str(&json).unwrap();
    assert_eq!(item, back);
}

#[test]
fn canonical_json_round_trips_a_lookup() {
    let item = sample_lookup();
    let json = serde_json::to_string(&item).unwrap();
    let back: Item = serde_json::from_str(&json).unwrap();
    assert_eq!(item, back);
}

#[test]
fn canonical_json_round_trips_a_chunk() {
    let item = sample_chunk();
    let json = serde_json::to_string(&item).unwrap();
    let back: Item = serde_json::from_str(&json).unwrap();
    assert_eq!(item, back);
}

#[test]
fn canonical_json_field_order_is_deterministic() {
    // The struct's declared field order is the wire order: the keys appear in exactly that
    // order in the serialised string, so a field reorder is caught here rather than silently
    // changing what gets hashed into the log.
    let json = serde_json::to_string(&sample_rule()).unwrap();
    let positions: Vec<usize> = [
        "\"id\"", "\"kind\"", "\"text\"", "\"bindings\"", "\"severity\"", "\"project\"",
        "\"tags\"", "\"expires\"", "\"key\"", "\"falsifier\"",
    ]
    .iter()
    .map(|key| json.find(key).unwrap_or_else(|| panic!("{key} missing from {json}")))
    .collect();
    let mut sorted = positions.clone();
    sorted.sort_unstable();
    assert_eq!(positions, sorted, "field order drifted from id/kind/text/bindings/severity/project/tags/expires/key/falsifier: {json}");
}

#[test]
fn kind_name_round_trips() {
    for (name, kind) in [
        ("rule", Kind::Rule),
        ("orientation", Kind::Orientation),
        ("report", Kind::Report),
        ("lookup", Kind::Lookup),
        ("chunk", Kind::Chunk),
    ] {
        assert_eq!(Kind::from_str(name).unwrap(), kind);
    }
    assert!(Kind::from_str("bogus").is_err());
}

// ------------------------------------------------------------ can_fire

#[test]
fn only_rule_and_orientation_can_fire() {
    assert!(Kind::Rule.can_fire());
    assert!(Kind::Orientation.can_fire());
    assert!(!Kind::Report.can_fire());
    assert!(!Kind::Lookup.can_fire());
    assert!(!Kind::Chunk.can_fire());
}

#[test]
fn severity_orders_heaviest_first() {
    assert!(Severity::Irreversible < Severity::Costly);
    assert!(Severity::Costly < Severity::HouseStyle);
}

// ------------------------------------------------------- falsifier field

#[test]
fn a_body_written_before_the_falsifier_field_existed_still_parses() {
    // A body from before the field existed has no "falsifier" key at all, not even null.
    // Constructed by hand with the key omitted entirely.
    let old_body = r#"{"id":"pre-existing-1","kind":"rule","text":"never force-push to main","bindings":[],"severity":"irreversible","project":null,"tags":[],"expires":null,"key":null}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body with no falsifier key must still parse");
    assert_eq!(item.falsifier, None, "a body written before this field existed must default to None, not fail to parse");
}

#[test]
fn a_falsifier_round_trips_through_canonical_json() {
    let mut item = sample_rule();
    item.falsifier = Some("the store starts reporting force-pushes to main with no revert".to_string());
    let json = serde_json::to_string(&item).unwrap();
    let back: Item = serde_json::from_str(&json).unwrap();
    assert_eq!(item, back);
}

// ----------------------------------------------------------- check field
//
// Every item already stored was written before this field existed, so its body has no
// "check" key. The canonical body is what is hashed into the event log's chain, so an item
// that never sets the field must serialise to exactly the bytes it always did.

#[test]
fn a_body_written_before_the_check_field_existed_still_parses() {
    // The shape of a stored body: the falsifier exists, the "check" key is omitted entirely.
    let old_body = r#"{"id":"pre-existing-1","kind":"rule","text":"never force-push to main","bindings":[],"severity":"irreversible","project":null,"tags":[],"expires":null,"key":null,"falsifier":"a force-push to main lands with no incident"}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body with no check key must still parse");
    assert_eq!(item.check, None, "a body written before this field existed must default to None, not fail to parse");
}

#[test]
fn an_item_without_a_check_serialises_with_no_check_key_at_all() {
    // Not `"check":null`: the key is fully absent, so the field contributes nothing to the
    // serialised bytes when unset and every stored item keeps its hash.
    let item = sample_rule();
    let json = serde_json::to_string(&item).unwrap();
    assert!(
        !json.contains("check"),
        "an item with no check must not mention the key at all, or the hash changes for every already-migrated item: {json}"
    );
}

#[test]
fn a_fully_populated_item_without_a_check_serialises_byte_for_byte_as_a_golden_literal() {
    // The whole canonical body, byte for byte, against a hand-written literal. The field
    // order test above only checks where each key sits, so a drifting value (a `Binding`
    // shape, a `Severity` spelling, a stray space) would pass it. The literal is written out in
    // full, not derived by serialising twice, so the test fails the moment the shape drifts.
    let item = golden_lookup();
    let json = serde_json::to_string(&item).unwrap();
    let golden = r#"{"id":"golden-lookup-1","kind":"lookup","text":"the release checklist lives in RELEASE.md","bindings":[{"target":{"kind":"path","value":"RELEASE.md"}}],"severity":"house_style","project":"thor2","tags":["release","process"],"expires":null,"key":"release-checklist","falsifier":"the release checklist moves out of RELEASE.md"}"#;
    assert_eq!(
        json, golden,
        "the canonical body drifted from the golden literal - this exact byte shape must stay \
             stable for every item already in a real store, check field or no"
    );
}

#[test]
fn every_check_form_round_trips_through_json() {
    for check in [
        Check::PathExists { path: "README.md".to_string() },
        Check::Contains { path: "README.md".to_string(), literal: "GPLv3".to_string() },
        Check::Absent { path: "README.md".to_string(), literal: "TODO".to_string() },
        Check::AbsentAll { path: "README.md".to_string(), literals: vec!["TODO".to_string(), "FIXME".to_string()] },
        Check::Forbidden { literals: vec!["TODO".to_string(), "FIXME".to_string()] },
        Check::Requires {
            when: "git commit".to_string(),
            required: vec!["issue:".to_string(), "no-issue".to_string()],
            exempt: Vec::new(),
        },
    ] {
        let json = serde_json::to_string(&check).unwrap();
        let back: Check = serde_json::from_str(&json).unwrap();
        assert_eq!(check, back, "round trip failed for {json}");
    }
}

#[test]
fn a_check_round_trips_through_a_full_item() {
    let mut item = sample_rule();
    item.check = Some(Check::Contains { path: "README.md".to_string(), literal: "GPLv3".to_string() });
    let json = serde_json::to_string(&item).unwrap();
    let back: Item = serde_json::from_str(&json).unwrap();
    assert_eq!(item, back);
}

#[test]
fn a_check_appears_after_falsifier_in_field_order_when_present() {
    // `check` is declared last, right after `falsifier`, so it serialises last whenever it is set.
    let mut item = sample_rule();
    item.check = Some(Check::PathExists { path: "README.md".to_string() });
    let json = serde_json::to_string(&item).unwrap();
    let falsifier_pos = json.find("\"falsifier\"").unwrap_or_else(|| panic!("falsifier missing from {json}"));
    let check_pos = json.find("\"check\"").unwrap_or_else(|| panic!("check missing from {json}"));
    assert!(falsifier_pos < check_pos, "check must serialise after falsifier, the struct's declared field order: {json}");
}

// ------------------------------------------- check field - AbsentAll variant
//
// `Check` uses serde's default externally-tagged form, so each variant's wire shape depends
// only on its own name and fields. Adding a variant changes nothing about how the others
// serialise or parse: an older body that never mentions "absent_all" still parses, and a
// `Check::Absent` serialises to the same golden literal as before.

#[test]
fn a_stored_body_carrying_the_old_absent_form_still_parses_after_absent_all_exists() {
    let old_body = r#"{"id":"pre-existing-2","kind":"orientation","text":"keep main.rs free of TODOs","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"a TODO lands in main.rs and stays there a week","check":{"absent":{"path":"src/main.rs","literal":"TODO"}}}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body carrying the old Absent form must still parse");
    assert_eq!(item.check, Some(Check::Absent { path: "src/main.rs".to_string(), literal: "TODO".to_string() }));
}

#[test]
fn a_stored_body_carrying_path_exists_still_parses_after_absent_all_exists() {
    let old_body = r#"{"id":"pre-existing-3","kind":"rule","text":"the changelog lives in CHANGELOG.md","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"CHANGELOG.md is removed or renamed","check":{"path_exists":{"path":"CHANGELOG.md"}}}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body carrying the old PathExists form must still parse");
    assert_eq!(item.check, Some(Check::PathExists { path: "CHANGELOG.md".to_string() }));
}

#[test]
fn a_stored_body_carrying_contains_still_parses_after_absent_all_exists() {
    let old_body = r#"{"id":"pre-existing-4","kind":"rule","text":"LICENSE keeps the GPLv3 grant","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"LICENSE stops mentioning GPLv3","check":{"contains":{"path":"LICENSE","literal":"GPLv3"}}}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body carrying the old Contains form must still parse");
    assert_eq!(item.check, Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }));
}

#[test]
fn adding_absent_all_does_not_change_how_path_exists_serialises() {
    let json = serde_json::to_string(&Check::PathExists { path: "CHANGELOG.md".to_string() }).unwrap();
    assert_eq!(json, r#"{"path_exists":{"path":"CHANGELOG.md"}}"#);
}

#[test]
fn adding_absent_all_does_not_change_how_contains_serialises() {
    let json =
        serde_json::to_string(&Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }).unwrap();
    assert_eq!(json, r#"{"contains":{"path":"LICENSE","literal":"GPLv3"}}"#);
}

#[test]
fn adding_absent_all_does_not_change_how_absent_serialises() {
    let json =
        serde_json::to_string(&Check::Absent { path: "src/main.rs".to_string(), literal: "TODO".to_string() }).unwrap();
    assert_eq!(json, r#"{"absent":{"path":"src/main.rs","literal":"TODO"}}"#);
}

#[test]
fn absent_all_serialises_its_literal_list_as_a_json_array_in_declared_order() {
    let check = Check::AbsentAll {
        path: "docs/STYLE.md".to_string(),
        literals: vec!["TODO".to_string(), "FIXME".to_string()],
    };
    let json = serde_json::to_string(&check).unwrap();
    assert_eq!(json, r#"{"absent_all":{"path":"docs/STYLE.md","literals":["TODO","FIXME"]}}"#);
}

#[test]
fn a_fully_populated_item_carrying_absent_all_serialises_byte_for_byte_as_a_golden_literal() {
    // The whole canonical body of an item carrying AbsentAll, against a hand-written literal.
    let mut item = golden_lookup();
    item.check = Some(Check::AbsentAll {
        path: "RELEASE.md".to_string(),
        literals: vec!["TODO".to_string(), "FIXME".to_string()],
    });
    let json = serde_json::to_string(&item).unwrap();
    let golden = r#"{"id":"golden-lookup-1","kind":"lookup","text":"the release checklist lives in RELEASE.md","bindings":[{"target":{"kind":"path","value":"RELEASE.md"}}],"severity":"house_style","project":"thor2","tags":["release","process"],"expires":null,"key":"release-checklist","falsifier":"the release checklist moves out of RELEASE.md","check":{"absent_all":{"path":"RELEASE.md","literals":["TODO","FIXME"]}}}"#;
    assert_eq!(json, golden, "the canonical body for an item carrying AbsentAll drifted from the golden literal: {json}");
}

/// A store never stops being readable by the build that follows it: the first conditional
/// check carried a bare string where the set now lives, and a newer build must still read it.
#[test]
fn a_conditional_check_written_before_the_set_existed_still_loads() {
    let old = r#"{"requires":{"when":"agent(","required":"model"}}"#;
    let check: Check = serde_json::from_str(old).expect("the older shape must still parse");
    assert_eq!(
        check,
        Check::Requires { when: "agent(".to_string(), required: vec!["model".to_string()], exempt: Vec::new() }
    );

    let new = r#"{"requires":{"when":"Agent","required":["haiku","sonnet"]}}"#;
    let check: Check = serde_json::from_str(new).unwrap();
    assert_eq!(
        check,
        Check::Requires {
            when: "Agent".to_string(),
            required: vec!["haiku".to_string(), "sonnet".to_string()],
            exempt: Vec::new(),
        }
    );
}

#[test]
fn requires_serialises_its_pair_as_when_and_a_required_array_in_declared_order() {
    let check = Check::Requires {
        when: "git commit".to_string(),
        required: vec!["issue:".to_string(), "no-issue".to_string()],
        exempt: Vec::new(),
    };
    let json = serde_json::to_string(&check).unwrap();
    assert_eq!(json, r#"{"requires":{"when":"git commit","required":["issue:","no-issue"]}}"#);
}

#[test]
fn a_fully_populated_item_carrying_requires_serialises_byte_for_byte_as_a_golden_literal() {
    // The whole canonical body of an item carrying Requires, against a hand-written literal.
    let mut item = golden_lookup();
    item.check = Some(Check::Requires { when: "git commit".to_string(), required: vec!["issue:".to_string()], exempt: Vec::new() });
    let json = serde_json::to_string(&item).unwrap();
    let golden = r#"{"id":"golden-lookup-1","kind":"lookup","text":"the release checklist lives in RELEASE.md","bindings":[{"target":{"kind":"path","value":"RELEASE.md"}}],"severity":"house_style","project":"thor2","tags":["release","process"],"expires":null,"key":"release-checklist","falsifier":"the release checklist moves out of RELEASE.md","check":{"requires":{"when":"git commit","required":["issue:"]}}}"#;
    assert_eq!(json, golden, "the canonical body for an item carrying Requires drifted from the golden literal: {json}");
}

// -------------------------------------------- check field - Forbidden variant
//
// As with AbsentAll, adding `Forbidden` changes nothing about how the four older checks
// serialise or parse: an older body never mentioning "forbidden" still parses for each of
// them, and each still serialises to the same golden literal.

#[test]
fn a_stored_body_carrying_the_old_absent_form_still_parses_after_forbidden_exists() {
    let old_body = r#"{"id":"pre-existing-5","kind":"orientation","text":"keep main.rs free of TODOs","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"a TODO lands in main.rs and stays there a week","check":{"absent":{"path":"src/main.rs","literal":"TODO"}}}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body carrying the old Absent form must still parse");
    assert_eq!(item.check, Some(Check::Absent { path: "src/main.rs".to_string(), literal: "TODO".to_string() }));
}

#[test]
fn a_stored_body_carrying_path_exists_still_parses_after_forbidden_exists() {
    let old_body = r#"{"id":"pre-existing-6","kind":"rule","text":"the changelog lives in CHANGELOG.md","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"CHANGELOG.md is removed or renamed","check":{"path_exists":{"path":"CHANGELOG.md"}}}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body carrying the old PathExists form must still parse");
    assert_eq!(item.check, Some(Check::PathExists { path: "CHANGELOG.md".to_string() }));
}

#[test]
fn a_stored_body_carrying_contains_still_parses_after_forbidden_exists() {
    let old_body = r#"{"id":"pre-existing-7","kind":"rule","text":"LICENSE keeps the GPLv3 grant","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"LICENSE stops mentioning GPLv3","check":{"contains":{"path":"LICENSE","literal":"GPLv3"}}}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body carrying the old Contains form must still parse");
    assert_eq!(item.check, Some(Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }));
}

#[test]
fn a_stored_body_carrying_absent_all_still_parses_after_forbidden_exists() {
    // AbsentAll is itself an older form here, in the sense this section protects.
    let old_body = r#"{"id":"pre-existing-8","kind":"orientation","text":"docs/STYLE.md keeps no stray TODO or FIXME markers","bindings":[],"severity":null,"project":null,"tags":[],"expires":null,"key":null,"falsifier":"a TODO or FIXME marker lands in docs/STYLE.md and stays a week","check":{"absent_all":{"path":"docs/STYLE.md","literals":["TODO","FIXME"]}}}"#;
    let item: Item = serde_json::from_str(old_body).expect("a body carrying the old AbsentAll form must still parse");
    assert_eq!(
        item.check,
        Some(Check::AbsentAll { path: "docs/STYLE.md".to_string(), literals: vec!["TODO".to_string(), "FIXME".to_string()] })
    );
}

#[test]
fn adding_forbidden_does_not_change_how_path_exists_serialises() {
    let json = serde_json::to_string(&Check::PathExists { path: "CHANGELOG.md".to_string() }).unwrap();
    assert_eq!(json, r#"{"path_exists":{"path":"CHANGELOG.md"}}"#);
}

#[test]
fn adding_forbidden_does_not_change_how_contains_serialises() {
    let json =
        serde_json::to_string(&Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() }).unwrap();
    assert_eq!(json, r#"{"contains":{"path":"LICENSE","literal":"GPLv3"}}"#);
}

#[test]
fn adding_forbidden_does_not_change_how_absent_serialises() {
    let json =
        serde_json::to_string(&Check::Absent { path: "src/main.rs".to_string(), literal: "TODO".to_string() }).unwrap();
    assert_eq!(json, r#"{"absent":{"path":"src/main.rs","literal":"TODO"}}"#);
}

#[test]
fn adding_forbidden_does_not_change_how_absent_all_serialises() {
    let json = serde_json::to_string(&Check::AbsentAll {
        path: "docs/STYLE.md".to_string(),
        literals: vec!["TODO".to_string(), "FIXME".to_string()],
    })
    .unwrap();
    assert_eq!(json, r#"{"absent_all":{"path":"docs/STYLE.md","literals":["TODO","FIXME"]}}"#);
}

#[test]
fn forbidden_serialises_its_literal_list_as_a_json_array_in_declared_order() {
    let check = Check::Forbidden { literals: vec!["TODO".to_string(), "FIXME".to_string()] };
    let json = serde_json::to_string(&check).unwrap();
    assert_eq!(json, r#"{"forbidden":{"literals":["TODO","FIXME"]}}"#);
}

#[test]
fn forbidden_serialises_with_no_path_key_at_all() {
    // Forbidden is the one form with nothing to anchor: a path field, even one nothing
    // reads, is caught here directly.
    let json = serde_json::to_string(&Check::Forbidden { literals: vec!["TODO".to_string()] }).unwrap();
    assert!(!json.contains("\"path\""), "Forbidden must carry no path key at all: {json}");
}

#[test]
fn a_fully_populated_item_carrying_forbidden_serialises_byte_for_byte_as_a_golden_literal() {
    // The whole canonical body of an item carrying Forbidden, against a hand-written literal.
    let mut item = golden_lookup();
    item.check = Some(Check::Forbidden { literals: vec!["TODO".to_string(), "FIXME".to_string()] });
    let json = serde_json::to_string(&item).unwrap();
    let golden = r#"{"id":"golden-lookup-1","kind":"lookup","text":"the release checklist lives in RELEASE.md","bindings":[{"target":{"kind":"path","value":"RELEASE.md"}}],"severity":"house_style","project":"thor2","tags":["release","process"],"expires":null,"key":"release-checklist","falsifier":"the release checklist moves out of RELEASE.md","check":{"forbidden":{"literals":["TODO","FIXME"]}}}"#;
    assert_eq!(json, golden, "the canonical body for an item carrying Forbidden drifted from the golden literal: {json}");
}

#[test]
fn target_kind_name_round_trips() {
    for (name, kind) in [
        ("path", TargetKind::Path),
        ("dir", TargetKind::Dir),
        ("symbol", TargetKind::Symbol),
        ("command", TargetKind::Command),
        ("project", TargetKind::Project),
        ("route", TargetKind::Route),
        ("host", TargetKind::Host),
    ] {
        assert_eq!(TargetKind::from_str(name).unwrap(), kind);
    }
    assert!(TargetKind::from_str("bogus").is_err());
}

/// The exemption of a `requires` check is stored only when it exists, and a
/// build from before it (kept here as `Before`, the variant as it stood)
/// reads a body that carries it: unknown keys are ignored, so the rule
/// still loads there and is judged with no exemption (stricter, never looser).
#[test]
fn an_exemption_is_written_only_when_it_exists_and_an_older_build_still_reads_it() {
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Before {
        Requires {
            when: String,
            #[serde(deserialize_with = "one_or_many")]
            required: Vec<String>,
        },
    }
    let plain = Check::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() };
    assert_eq!(serde_json::to_string(&plain).unwrap(), r#"{"requires":{"when":"Agent","required":["haiku"]}}"#);

    let with = Check::Requires {
        when: "Agent".to_string(),
        required: vec!["haiku".to_string()],
        exempt: vec!["to=me@example.test".to_string()],
    };
    let json = serde_json::to_string(&with).unwrap();
    assert_eq!(json, r#"{"requires":{"when":"Agent","required":["haiku"],"exempt":["to=me@example.test"]}}"#);
    assert_eq!(serde_json::from_str::<Check>(&json).unwrap(), with);
    assert_eq!(
        serde_json::from_str::<Before>(&json).expect("an older build must still parse the body"),
        Before::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()] }
    );
}

/// A rule stored by v2.6.13 has no `exempt` list in its `requires` check: it loads with none.
#[test]
fn a_requires_check_written_before_the_exempt_list_loads_with_none() {
    let old = r#"{"requires":{"when":"Agent","required":["model=sonnet","model=haiku"]}}"#;
    let check: Check = serde_json::from_str(old).expect("the old form is not damage");
    let Check::Requires { when, required, exempt } = &check else { panic!("{check:?}") };
    assert_eq!(when, "Agent");
    assert_eq!(required.len(), 2);
    assert!(exempt.is_empty());
    assert_eq!(serde_json::to_string(&check).unwrap(), old, "written back unchanged, so no body or hash moves");
}
