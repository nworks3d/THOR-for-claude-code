use super::*;

/// Why: counting a check by its FORM instead of by
/// what it can do. A `Forbidden` check reads as the strongest thing in the
/// store, and it is - but only on an item bound Always, because
/// `absent_guard::find_forbidden_violation` is fed the Always pool and
/// nothing else. Bound to a moment instead, it passes the write gate,
/// counted as blocking, and can never block. Found by a review reading the
/// guard's arms rather than the check list.
#[test]
fn a_forbidden_check_without_an_always_binding_is_counted_as_blocking_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();

        let mut reaches = rule("forbidden-and-pinned");
        reaches.check = Some(model::item::Check::Forbidden { literals: vec!["\u{2014}".to_string()] });
        legacy_declare(&mut s, &reaches);

        let mut cannot = rule("forbidden-but-not-pinned");
        cannot.text = "a webhook retry backs off before it gives up entirely, and its log never carries U+2014".to_string();
        cannot.project = Some("fixture-project".to_string());
        cannot.bindings = vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Path,
            value: "server/lib/mail.js".to_string(),
        }];
        cannot.check = Some(model::item::Check::Forbidden { literals: vec!["\u{2014}".to_string()] });
        store::declare(&mut s, "s", "l", "a", &cannot).unwrap();
    }
    let line = proof_line(&db, false);
    assert!(line.contains("1 can refuse a write that introduces"), "{line}");
    assert!(line.contains("1 block nothing at all"), "{line}");
}

/// The `Requires` counterpart to the `Forbidden` test just above: reach
/// is a `Command` target, never Always - the gate refuses declaring a
/// `Requires` check bound Always outright (`gate::declare` ground 23), so
/// `can_refuse` must count it exactly the way `absent_guard::
/// find_requires_violation` decides reach: through a Command target, and
/// nothing else.
///
/// THE "CANNOT" ITEM IS LEGACY ON PURPOSE. Ground 24 (`gate::declare`)
/// now also requires a `Requires` check to carry a Command binding, for
/// its trigger to name or to sit inside - which makes a Path-bound
/// `Requires` item like this one impossible to CREATE through `declare`
/// any more. A real store
/// can still hold one from before that ground existed, and `can_refuse`
/// has to read it correctly regardless, so this fixture is written
/// straight to the log (`legacy_declare`) rather than through the gate.
#[test]
fn a_requires_check_bound_to_a_command_is_counted_as_blocking_an_unbound_one_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();

        let mut reaches = rule("requires-bound-to-a-command");
        reaches.bindings = vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Command,
            value: "Agent".to_string(),
        }];
        reaches.check = Some(model::item::Check::Requires {
            when: "Agent".to_string(),
            required: vec!["haiku".to_string(), "sonnet".to_string()],
            exempt: Vec::new(),
        });
        legacy_declare(&mut s, &reaches);

        let mut cannot = rule("requires-bound-to-a-path");
        cannot.text = "a webhook retry backs off before it gives up entirely".to_string();
        cannot.project = Some("fixture-project".to_string());
        cannot.bindings = vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Path,
            value: "server/lib/mail.js".to_string(),
        }];
        cannot.check =
            Some(model::item::Check::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() });
        legacy_declare(&mut s, &cannot);
    }
    let line = proof_line(&db, false);
    assert!(line.contains("1 can refuse a write that introduces"), "{line}");
    assert!(line.contains("1 block nothing at all"), "{line}");
}

/// The mirror: a `PathExists` check is NOT merely a currency proof when it
/// meets the location arm's bar (Irreversible, plus a binding equal to the
/// check's own path). Then it refuses a write for WHERE it lands.
#[test]
fn a_path_exists_check_that_meets_the_location_bar_is_counted_as_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();

        let mut blocks = rule("frozen-place");
        blocks.severity = Some(model::item::Severity::Irreversible);
        blocks.project = Some("fixture-project".to_string());
        blocks.bindings =
            vec![model::item::Binding::Target { kind: model::item::TargetKind::Dir, value: "frozen".to_string() }];
        blocks.check = Some(model::item::Check::PathExists { path: "frozen".to_string() });
        store::declare(&mut s, "s", "l", "a", &blocks).unwrap();

        let mut currency = rule("just-currency");
        currency.text = "the estimator rounds a quote up to whole cents".to_string();
        currency.project = Some("fixture-project".to_string());
        currency.bindings = vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Path,
            value: "server/lib/quote.js".to_string(),
        }];
        currency.check = Some(model::item::Check::PathExists { path: "server/lib/quote.js".to_string() });
        store::declare(&mut s, "s", "l", "a", &currency).unwrap();
    }
    let line = proof_line(&db, false);
    assert!(line.contains("1 can refuse a write for landing in a place"), "{line}");
    assert!(line.contains("1 block nothing at all"), "severity below Irreversible does not block: {line}");
}

/// Why: a health check that reads as fully healthy
/// while almost nothing in the store can actually block anything. Every
/// other line here was green with proof coverage at 2 of
/// 2999, and no line said so.
#[test]
fn the_proof_line_reports_coverage_and_never_stays_silent_at_zero() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        store::declare(&mut s, "s", "l", "a", &rule("prose-only")).unwrap();
    }
    let line = proof_line(&db, false);
    assert!(line.contains("0 of 1"), "a store with no provable rule must say so: {line}");
    assert!(line.contains("block"), "and say what the number decides: {line}");
}

/// THE NEW POPULATION, since gate ground 11 (continued, command) started
/// asking a heavy Command-anchored fact the SHARPER question instead of
/// the plain one: how many answered it with `no-catch-on-command:<why>`
/// must show up on this same line, not just the plainer
/// `no-literal:<why>` bucket the line already counted - and a plain
/// no-literal answer on a PATH anchor must not be mistaken for one.
#[test]
fn the_proof_line_counts_heavy_command_anchored_rules_answered_with_the_sharper_tag() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();

        let mut command_answered = rule("command-anchored-no-catch");
        command_answered.text = "an archive run never skips the owner's own pathspec".to_string();
        command_answered.severity = Some(model::item::Severity::Irreversible);
        command_answered.bindings =
            vec![Binding::Target { kind: TargetKind::Command, value: "git archive".to_string() }];
        command_answered.tags = vec![format!(
            "{}the pathspec in 'git archive HEAD' is chosen at call time",
            store::NO_CATCH_ON_COMMAND_REASON_PREFIX
        )];
        store::declare(&mut s, "s", "l", "a", &command_answered).unwrap();

        let mut path_answered = rule("path-anchored-no-literal");
        path_answered.text = "a webhook retry backs off before it gives up entirely".to_string();
        path_answered.project = Some("fixture-project".to_string());
        path_answered.severity = Some(model::item::Severity::Irreversible);
        path_answered.bindings =
            vec![Binding::Target { kind: TargetKind::Path, value: "server/lib/mail.js".to_string() }];
        path_answered.tags = vec![format!(
            "{}an authorised mail.js send looks exactly like an unauthorised one",
            store::NO_LITERAL_REASON_PREFIX
        )];
        store::declare(&mut s, "s", "l", "a", &path_answered).unwrap();
    }
    let line = proof_line(&db, false);
    assert!(line.contains("1 of those anchored to a command"), "names the new population: {line}");
}

/// Why: `without_reason` was a bare count nobody could
/// act on, because nothing said which rules made it up. Sorted OLDEST
/// first (`first_seq` - the earliest event this
/// store holds for the id), because a bare answer is never re-asked by
/// any backlog burn (`TeethAnswer::Bare`'s own doc comment): the longer
/// one has sat bare, the less likely anyone still remembers why, and the
/// more it deserves the next look. A REASONED answer must never appear in
/// this list at all - it already said why, which is the whole point of
/// the distinction this line draws.
#[test]
fn proof_line_names_the_bare_no_catch_rules_oldest_first_and_never_a_reasoned_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();

        // Declared first, so its own first event carries the lowest seq
        // in this store - the oldest thing here, bare with no reason.
        let mut oldest = rule("bare-and-oldest");
        oldest.text = "the first bare rule this fixture ever declared".to_string();
        oldest.tags = vec![store::NO_LITERAL_TAG.to_string()];
        legacy_declare(&mut s, &oldest);

        // Declared second: bare too, but newer, so it must sort after
        // the one above.
        let mut newer = rule("bare-and-newer");
        newer.text = "a second bare rule this fixture declared afterward".to_string();
        newer.tags = vec![store::NO_LITERAL_TAG.to_string()];
        legacy_declare(&mut s, &newer);

        // A reasoned answer, declared through the real gate - must never
        // show up in the bare list, however old it is.
        let mut reasoned = rule("reasoned-not-bare");
        reasoned.text = "a rule that actually said why nothing can catch it".to_string();
        reasoned.tags = vec![format!("{}this fixture quotes 'the same call' as its reason", store::NO_LITERAL_REASON_PREFIX)];
        store::declare(&mut s, "s", "l", "a", &reasoned).unwrap();
    }
    let line = proof_line(&db, false);
    let named: Vec<&str> = line.lines().filter(|l| l.starts_with("  bare no-catch:")).collect();
    assert_eq!(named.len(), 2, "only the bare items, never a reasoned one: {line}");
    assert!(named[0].contains("bare-and-oldest"), "the older bare item must be named first: {line}");
    assert!(named[1].contains("bare-and-newer"), "{line}");
}

/// THE TWENTY-ITEM CAP, the same `NAMES_AT_MOST`/`name_cap` mechanism
/// `decay_line`'s and `judgement_debt_line`'s own named lists already
/// share: past twenty, the rest are held back and counted in a tail line
/// - `--full` lifts it, same as it already does for those two.
#[test]
fn proof_line_caps_the_bare_no_catch_list_at_twenty_with_a_tail_and_full_names_them_all() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        for n in 0..25 {
            let mut item = rule(&format!("bare-{n:02}"));
            item.tags = vec![store::NO_LITERAL_TAG.to_string()];
            legacy_declare(&mut s, &item);
        }
    }
    let capped = proof_line(&db, false);
    let capped_named = capped.lines().filter(|l| l.starts_with("  bare no-catch: bare-")).count();
    assert_eq!(capped_named, NAMES_AT_MOST, "must name at most twenty: {capped}");
    assert!(capped.contains("  bare no-catch: and 5 more, not named here"), "{capped}");

    let full = proof_line(&db, true);
    let full_named = full.lines().filter(|l| l.starts_with("  bare no-catch: bare-")).count();
    assert_eq!(full_named, 25, "--full must name every one of them: {full}");
    assert!(!full.contains("not named here"), "{full}");
}

/// THE CLASS OF BUG THIS CLOSES: a summary count and the named list
/// sitting right under it silently disagreeing about what they counted -
/// this project has already hit exactly that once, on `unjudged_line`,
/// where the summary said none were open while a fuller read still
/// found some. `without_reason` and `bare` are built in the SAME branch of the
/// SAME loop over the SAME `fireable` population (see `proof_line`'s own
/// body), so within one call they cannot disagree - this test pins that
/// down as a standing invariant, not an accident of today's code, by
/// reading the actual claimed number back out of the real sentence
/// (`number_before`) rather than hard-coding what it "should" say.
#[test]
fn proof_line_the_bare_no_catch_count_in_its_own_summary_always_equals_its_named_list() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        for n in 0..7 {
            let mut item = rule(&format!("bare-invariant-{n:02}"));
            item.tags = vec![store::NO_LITERAL_TAG.to_string()];
            legacy_declare(&mut s, &item);
        }
        // A reasoned answer too - a bug that folded the two answers
        // together would inflate the count without inflating the list,
        // and this is what would catch that.
        let mut reasoned = rule("reasoned-invariant");
        reasoned.tags = vec![format!("{}this fixture quotes 'the same call' as its reason", store::NO_LITERAL_REASON_PREFIX)];
        legacy_declare(&mut s, &reasoned);
    }
    // --full: the named list must never be capped, or a real mismatch
    // past the cap would hide behind the tail line instead of failing.
    let line = proof_line(&db, true);
    let claimed = number_before(&line, " of those without saying why");
    let named = line.lines().filter(|l| l.starts_with("  bare no-catch:")).count();
    assert_eq!(claimed, named, "the summary count and its own named list must agree: {line}");
    assert_eq!(claimed, 7, "sanity: exactly the seven bare fixtures, never the reasoned one: {line}");
}

#[test]
fn the_proof_line_is_part_of_the_report_not_an_optional_extra() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        store::declare(&mut s, "s", "l", "a", &rule("prose-only")).unwrap();
    }
    let lines = report(&db, None, None, None, None, None, false, None);
    assert!(
        lines.iter().any(|l| l.starts_with("provable rules:")),
        "the health check must report proof coverage every run: {lines:?}"
    );
}
