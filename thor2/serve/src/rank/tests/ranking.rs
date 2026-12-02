use super::*;

/// Five starter notes and one of the owner's own meet at one moment: three
/// starter notes stay, the owner's note is never cut.
#[test]
fn a_place_shows_at_most_three_starter_notes_and_never_cuts_the_owners_own() {
    let mut items: Vec<LiveItem> = (0..5)
        .map(|n| {
            let mut c = base(&format!("starter-{n}"), Kind::Rule);
            c.item.tags = vec![STARTER_TAG.to_string()];
            c
        })
        .collect();
    items.push(base("owners-own", Kind::Rule));
    let ids: Vec<String> = select(&items, &input_matching_base()).into_iter().map(|h| h.id).collect();
    assert_eq!(ids.iter().filter(|id| id.starts_with("starter-")).count(), MAX_STARTER_NOTES_PER_PLACE, "{ids:?}");
    assert!(ids.contains(&"owners-own".to_string()), "{ids:?}");
    // A pinned starter note is session-start material and never counts here.
    let mut pinned = base("starter-pinned", Kind::Rule);
    pinned.item.tags = vec![STARTER_TAG.to_string()];
    pinned.item.bindings = vec![Binding::Always];
    assert!(!is_starter_note(&pinned.item));
}

// ------------------------------------------------------ project scope

#[test]
fn heaviest_severity_ranks_first() {
    let mut irr = base("i", Kind::Rule);
    irr.item.severity = Some(Severity::Irreversible);
    let mut costly = base("c", Kind::Rule);
    costly.item.severity = Some(Severity::Costly);
    let hits = select(&[costly, irr], &input_matching_base());
    assert_eq!(hits[0].id, "i");
    assert_eq!(hits[1].id, "c");
}

#[test]
fn a_missing_severity_never_ranks_as_a_middle_value() {
    // Derived Ord on Option<Severity> would put None FIRST (ahead of
    // Irreversible). This proves a severity-less item sinks BELOW every
    // severity, not above Irreversible and not between Costly and
    // HouseStyle either.
    let mut irr = base("i", Kind::Rule);
    irr.item.severity = Some(Severity::Irreversible);
    let mut house = base("h", Kind::Rule);
    house.item.severity = Some(Severity::HouseStyle);
    let mut none = base("n", Kind::Rule);
    none.item.severity = None;
    let hits = select(&[none, house, irr], &input_matching_base());
    assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), vec!["i", "h", "n"]);
}

#[test]
fn an_item_naming_what_actually_happened_beats_a_generic_item() {
    let mut generic = base("g", Kind::Rule);
    generic.item.severity = Some(Severity::Costly);
    generic.item.text = "be careful with deployments in general".to_string();
    let mut specific = base("s", Kind::Rule);
    specific.item.severity = Some(Severity::Costly);
    specific.item.text = "docker-compose.yml controls the payment-gateway container".to_string();
    let input = ServeInput {
        // Both items carry base's default Moment(Configure) binding, so
        // this must still resolve it to get either item selected at all -
        // only the CLOSENESS tiebreaker below is what this test is
        // actually about.
        moments: vec![Action::Configure],
        targets: vec![],
        context: "docker compose -f docker-compose.yml up payment-gateway".to_string(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    };
    let hits = select(&[generic, specific], &input);
    assert_eq!(hits[0].id, "s", "the item naming the real command/path must rank first");
}

/// THE INVERSION THIS FIXES, measured on the owner's real store
/// Opening the busiest file in it showed four general
/// warnings about deploying and NONE of the twelve facts about that very
/// file. Severity decided everything and closeness was never consulted
/// across bands, so a rule bound to a broad moment always beat one
/// anchored at the file in your hands. The general rule still reaches you
/// at the moment it is about; the specific one had only that one chance.
#[test]
fn a_fact_anchored_at_this_file_beats_a_general_one_of_the_same_weight() {
    let mut anchored = base("anchored", Kind::Rule);
    anchored.item.severity = Some(Severity::Costly);
    anchored.item.bindings =
        vec![Binding::Target { kind: TargetKind::Path, value: "deploy/compose.yml".to_string() }];

    let mut general = base("general", Kind::Rule);
    general.item.severity = Some(Severity::Costly);
    general.item.bindings = vec![Binding::Moment(Action::Deploy)];

    let mut input = ServeInput::default();
    input.add_file("deploy/compose.yml");
    input.moments.push(Action::Deploy);

    let hits = select(&[general, anchored], &input);
    assert_eq!(hits[0].id, "anchored", "the fact about this very file must come first");
}

/// AND THE LINE THAT MAKES THAT SAFE. An irreversible warning keeps the top
/// band whatever else is true: measured before shipping the rule above,
/// plain closeness-first would have pushed six irreversible warnings out of
/// their place on this store. A memory that shows the handy note instead of
/// the one that stops you wrecking production is worse than one that shows
/// neither.
#[test]
fn an_irreversible_warning_is_never_displaced_by_a_closer_lighter_one() {
    let mut anchored = base("anchored-light", Kind::Rule);
    anchored.item.severity = Some(Severity::HouseStyle);
    anchored.item.bindings =
        vec![Binding::Target { kind: TargetKind::Path, value: "deploy/compose.yml".to_string() }];

    let mut hard = base("hard-general", Kind::Rule);
    hard.item.severity = Some(Severity::Irreversible);
    hard.item.bindings = vec![Binding::Moment(Action::Deploy)];

    let mut input = ServeInput::default();
    input.add_file("deploy/compose.yml");
    input.moments.push(Action::Deploy);

    let hits = select(&[anchored, hard], &input);
    assert_eq!(hits[0].id, "hard-general", "nothing lighter may take an irreversible warning's place");
}

#[test]
fn ranking_never_falls_back_to_sentence_length() {
    // Named after the defect it prevents: an earlier version silently
    // built a length lottery into this exact tiebreaker, and it dropped
    // six of ten irreversible rules by length alone. Ten irreversible
    // items, identical severity, identical (zero) closeness, varying only
    // in text length - the cut must never correlate with length.
    let mut items = Vec::new();
    for i in 0..10 {
        let mut c = base(&format!("item-{i}"), Kind::Rule);
        c.item.severity = Some(Severity::Irreversible);
        // deliberately alternate short/long so a length-based sort would
        // reorder these away from plain id order
        c.item.text = if i % 2 == 0 { "short".to_string() } else { "long text ".repeat(20) };
        items.push(c);
    }
    let hits = select(&items, &input_matching_base());
    let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    let mut expected: Vec<String> = (0..10).map(|i| format!("item-{i}")).collect();
    expected.sort();
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_eq!(ids, expected, "tie order must be id order, never correlated with text length");
}

#[test]
fn at_equal_severity_a_rule_that_can_refuse_ranks_above_a_note_that_only_informs() {
    use model::item::Check;
    let on_agent = |id: &str, check: Option<Check>, severity: Option<Severity>| {
        let mut c = base(id, Kind::Rule);
        c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() }];
        c.item.severity = severity;
        c.item.check = check;
        c
    };
    let forbidden = || Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    let items = vec![
        on_agent("a-note-1", None, None),
        on_agent("a-note-2", None, None),
        on_agent("a-note-3", None, None),
        on_agent("a-note-4", None, None),
        on_agent("z-rule", forbidden(), None),
        // Severity is still the first key: a heavier note beats a lighter rule.
        on_agent("m-heavy-note", None, Some(Severity::Costly)),
    ];
    let got = ids(select(&items, &running("Agent")));
    assert_eq!(got[0], "m-heavy-note", "{got:?}");
    assert_eq!(got[1], "z-rule", "the refusing rule must make the block of four: {got:?}");
}

/// THE BLOCK, NOT ONLY THE ORDER: the four places a block has go to the
/// rule that can refuse before the notes that only inform, at equal
/// severity, wherever the pool comes from (a file, a command, a moment) -
/// and its id sorting last changes nothing.
#[test]
fn the_shown_block_keeps_a_refusing_rule_over_informing_notes_at_equal_severity() {
    use model::item::Check;
    let forbidden = || Some(Check::Forbidden { literals: vec!["--force".to_string()] });
    let pool = |binding: Binding, input: ServeInput| {
        let mut items: Vec<LiveItem> = (1..=5)
            .map(|n| {
                let mut c = base(&format!("a-note-{n}"), Kind::Rule);
                c.item.bindings = vec![binding.clone()];
                c.item.severity = Some(Severity::HouseStyle);
                c
            })
            .collect();
        let mut rule = base("z-rule", Kind::Rule);
        rule.item.bindings = vec![binding];
        rule.item.severity = Some(Severity::HouseStyle);
        rule.item.check = forbidden();
        items.push(rule);
        let shown = crate::render::cap(select(&items, &input));
        assert_eq!(shown.withheld, 2, "six apply, four fit");
        shown.shown.into_iter().map(|r| r.id).collect::<Vec<_>>()
    };
    let mut file = ServeInput::default();
    file.add_file("deploy.sh");
    let at_file = pool(Binding::Target { kind: TargetKind::Path, value: "deploy.sh".to_string() }, file);
    assert_eq!(at_file[0], "z-rule", "{at_file:?}");
    let at_command = pool(Binding::Target { kind: TargetKind::Command, value: "Agent".to_string() }, running("Agent"));
    assert_eq!(at_command[0], "z-rule", "{at_command:?}");
    let at_moment = pool(Binding::Moment(Action::Configure), input_matching_base());
    assert_eq!(at_moment[0], "z-rule", "{at_moment:?}");
}

#[test]
fn target_matches_is_the_only_definition_used_here() {
    // Pins the single-normalization doctrine (R6) locally: target_matches
    // must go through model::normalize, never re-implement comparison.
    assert!(target_matches(TargetKind::Path, r"A\B.rs", TargetKind::Path, "a/b.rs"));
    assert!(!target_matches(TargetKind::Path, "a/b.rs", TargetKind::Symbol, "a/b.rs"));
}

// Read-only calls and file anchors

/// At `git tag` (a commit moment) the notes bound to the `git tag` command must be
/// shown, not outranked on id order by notes that only reach the call through
/// the broad moment. Its id sorts last on purpose.
#[test]
fn a_note_bound_to_the_very_command_comes_before_moment_notes() {
    for moment_notes in [3, 5] {
        let mut items: Vec<LiveItem> = (0..moment_notes).map(|n| moment_note(&format!("a{n}"), None)).collect();
        items.push(command_note("z-tag", "git tag", None));
        let ids = ids_at(&items, &at_git_tag());
        assert_eq!(ids.len(), moment_notes + 1);
        assert_eq!(ids[0], "z-tag", "with {moment_notes} moment notes: {ids:?}");
        assert!(ids.iter().position(|i| i == "z-tag").unwrap() < 4);
    }
}

/// The top band is untouched: a warning about something irreversible still
/// comes before a command-bound note with no severity.
#[test]
fn an_irreversible_moment_note_still_comes_before_a_command_note() {
    let items = vec![command_note("a-cmd", "git tag", None), moment_note("z-irrev", Some(Severity::Irreversible))];
    assert_eq!(ids_at(&items, &at_git_tag()), vec!["z-irrev", "a-cmd"]);
}

/// A command that is not the one being run earns nothing. Such a note can
/// only be in the pool through another binding (here the commit moment),
/// and then it ranks as a moment note: id order decides.
#[test]
fn a_command_that_is_not_this_call_gets_no_bonus() {
    let mut other = command_note("z-push", "git push", None);
    other.item.bindings.push(Binding::Moment(Action::Commit));
    let items = vec![moment_note("a0", None), other];
    assert_eq!(ids_at(&items, &at_git_tag()), vec!["a0", "z-push"]);
}
