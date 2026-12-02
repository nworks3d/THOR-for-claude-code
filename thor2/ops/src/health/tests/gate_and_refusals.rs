use super::*;

/// FALSE BLOCKS AS A NUMBER: each real refusal
/// a transcript) is linked to what happened to its rule within 7 days. A
/// rule weakened or retracted after refusing is a probable false block; one
/// left alone, one weakened only after the window, a refusal nobody
/// verified and a refusal older than the 30 days are not counted.
#[test]
fn refusal_outcomes_link_each_real_refusal_to_what_happened_to_its_rule() {
    let dir = tempfile::tempdir().unwrap();
    let transcripts = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let force_rule = |id: &str| {
        let mut r = rule(id);
        r.text = format!("never run git push with --force ({id})");
        r.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }];
        r.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
        r
    };
    let call = serde_json::json!({"command": "git push --force origin main"});
    let weaken = |s: &mut EventStore, id: &str| {
        let item = force_rule(id);
        let mut cleared = item.clone();
        cleared.check = None;
        let baseline = model::gate::ClearedFields { check: true, ..Default::default() }.baseline(&item);
        store::revise_because(s, "s", "l", "mcp", &baseline, &cleared, &item, Some("the --force check blocked a legitimate push")).unwrap();
    };
    {
        let mut s = EventStore::new(&db).unwrap();
        for id in ["rule-weak", "rule-gone", "rule-same", "rule-late"] {
            legacy_declare(&mut s, &force_rule(id));
        }
        for (id, tool) in [("rule-weak", "toolu_1"), ("rule-gone", "toolu_2"), ("rule-same", "toolu_3"), ("rule-late", "toolu_4")] {
            serve::attest::fixture::field_refusal(
                &mut s,
                transcripts.path(),
                serve::attest::fixture::SESSION,
                id,
                tool,
                "Bash",
                call.clone(),
                "git push --force origin main",
            );
        }
        // A refusal no transcript backs: never counted.
        serve::deliver::record_gate_outcome(&mut s, &serve::deliver::GateOutcome { session_id: serve::attest::fixture::SESSION, lineage_id: "l", actor: "hook", at: "2026-09-28T00:00:02Z", refused: true, entity_id: "rule-same", target: "git push --force origin main", tool_use_id: Some("toolu_5") });
        weaken(&mut s, "rule-weak");
        store::retract(&mut s, "s", "l", "mcp", "rule-gone", "the --force check blocked a legitimate push", None).unwrap();
        // Three weeks of other work go by before this one is weakened.
        serve::deliver::record_delivery(&mut s, "other", "other", "hook", "2026-10-20T00:00:00Z", &["rule-same".to_string()]);
        weaken(&mut s, "rule-late");
    }
    let now = serve::time::unix_from_iso8601("2026-10-25T00:00:00Z").unwrap();
    let lines = refusal_outcomes_at(&db, false, now);
    assert!(lines[0].starts_with("refusal outcomes: 4 real refusal(s) in the last 30 days, 2 followed by weakening or retract of the refusing rule within 7 days (probable false blocks), "), "{lines:?}");
    assert!(lines[0].contains(&model::refusal_outcome::rate_words(2, 4)), "{lines:?}");
    assert!(!lines[0].contains("--full"), "two are fewer than the cap, so every one is listed: {lines:?}");
    assert_eq!(lines.len() - 1, 2, "the probable false blocks are named even without --full: {lines:?}");

    let full = refusal_outcomes_at(&db, true, now);
    assert_eq!(full.len(), 3, "{full:?}");
    assert!(full.iter().any(|l| l.starts_with("  probable false block: 'rule-weak' refused 'git push --force origin main' at log seq ") && l.contains(", then weakened (check cleared) at log seq ")), "{full:?}");
    assert!(full.iter().any(|l| l.starts_with("  probable false block: 'rule-gone' refused 'git push --force origin main' at log seq ") && l.contains(", then retracted at log seq ")), "{full:?}");
    assert!(!full[0].contains("--full lists them"), "{full:?}");

    // Silent: every refusal is older than the 30 days.
    let later = serve::time::unix_from_iso8601("2026-12-25T00:00:00Z").unwrap();
    assert!(refusal_outcomes_at(&db, true, later).is_empty());
    // Silent: a store that never refused anything.
    let quiet = dir.path().join("quiet.db");
    {
        let mut s = EventStore::new(&quiet).unwrap();
        legacy_declare(&mut s, &force_rule("rule-quiet"));
    }
    assert!(refusal_outcomes_at(&quiet, true, now).is_empty());
}

/// A long list of probable false blocks stops at the cap and says how many
/// more there are, unless --full; a secret in a refused call is shown
/// redacted.
#[test]
fn refusal_outcomes_cap_the_named_blocks_and_redact_the_refused_call() {
    let dir = tempfile::tempdir().unwrap();
    let transcripts = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let ids: Vec<String> = (0..10).map(|n| format!("rule-{n:02}")).collect();
    {
        let mut s = EventStore::new(&db).unwrap();
        for (n, id) in ids.iter().enumerate() {
            let mut r = rule(id);
            r.text = format!("never run git push with --force ({id})");
            r.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }];
            r.check = Some(Check::Forbidden { literals: vec!["--force".to_string()] });
            legacy_declare(&mut s, &r);
            let command = if n == 0 {
                "git push --force --token ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD origin main".to_string()
            } else {
                "git push --force origin main".to_string()
            };
            serve::attest::fixture::field_refusal(
                &mut s,
                transcripts.path(),
                serve::attest::fixture::SESSION,
                id,
                &format!("toolu_{n}"),
                "Bash",
                serde_json::json!({"command": command}),
                &command,
            );
            store::retract(&mut s, "s", "l", "mcp", id, "the --force check blocked a legitimate push", None).unwrap();
        }
    }
    let now = serve::time::unix_from_iso8601("2026-10-01T00:00:00Z").unwrap();
    let lines = refusal_outcomes_at(&db, false, now);
    assert_eq!(lines.len(), 1 + model::store::FALSE_BLOCKS_LISTED + 1, "{lines:?}");
    assert!(lines[0].contains("--full lists them all, the rules that refused the most calls first."), "{lines:?}");
    assert_eq!(lines.last().unwrap(), "  probable false block: and 2 more, not listed here");
    let first = lines.iter().find(|l| l.contains("'rule-00'")).expect("rule-00 is named");
    assert!(first.contains("[redacted]") && !first.contains("ghp_abcdef"), "{first}");
    let full = refusal_outcomes_at(&db, true, now);
    assert_eq!(full.len(), 1 + 10, "--full names every one: {full:?}");
}

#[test]
fn the_gate_line_says_plainly_when_the_gate_has_never_done_anything() {
    // A fresh store must not read as "fine". A gate with zero refusals is
    // either a very well behaved session or a gate that is not wired in,
    // and the line has to leave both readings open rather than print a
    // reassuring nothing.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let _ = EventStore::new(&db).unwrap();
    }
    let line = gate_line(&db);
    assert!(line.contains("never refused"), "{line}");
}

#[test]
fn the_gate_line_counts_refusals_and_stand_asides_apart() {
    // Apart, and never summed: a refusal is visible to whoever it
    // refused, a stand-aside is visible to nobody, and it was exactly the
    // invisible half that hid a broken gate for the whole of 2.0 until
    //
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        for (kind, id) in [
            (thor_core::event_store::EventKind::GateRefused, "rule-a"),
            (thor_core::event_store::EventKind::GateRefused, "rule-a"),
            (thor_core::event_store::EventKind::GateRefused, "rule-b"),
            (thor_core::event_store::EventKind::GateStoodAside, "rule-c"),
        ] {
            s.append_event("s", "l", "t", kind, id, None, "{}").unwrap();
        }
    }
    let line = gate_line(&db);
    assert!(line.contains("3 refusals"), "{line}");
    assert!(line.contains("2 distinct rules"), "the same rule twice is one rule: {line}");
    assert!(line.contains("1 stand-aside"), "{line}");
}

/// THOR's own records share the `gate_stood_aside` kind without being a
/// stand-aside: the attester's verification of every write at each Stop,
/// the evaluation validator's record and the A4 cutoff. Counted as
/// stand-asides they would swell the one count that says the gate held
/// off.
#[test]
fn the_gate_line_never_counts_thors_own_records_as_stand_asides() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let stood = thor_core::event_store::EventKind::GateStoodAside;
        s.append_event("s", "l", "hook", stood, "rule-c", None, "{}").unwrap();
        for actor in [model::store::ATTESTER_ACTOR, model::store::EVAL_VALIDATOR_ACTOR, "retest"] {
            s.append_event("s", "l", actor, stood, "rule-d", None, "{}").unwrap();
        }
    }
    let line = gate_line(&db);
    assert!(line.contains(" 1 stand-asides, lifetime"), "only the hook's own stand-aside counts: {line}");
}

#[test]
fn the_gate_line_is_part_of_the_report_not_an_optional_extra() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let _ = EventStore::new(&db).unwrap();
    }
    let lines = report(&db, None, None, None, None, None, false, None);
    assert!(lines.iter().any(|l| l.starts_with("gate:")), "{lines:#?}");
}

/// A call a rule let through on the owner's own words is listed for him in the short summary.
#[test]
fn a_call_let_through_on_the_owners_words_is_listed_for_him() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let now = serve::time::now_unix();
    {
        let mut s = EventStore::new(&db).unwrap();
        assert!(owner_asked_lines(&db, now).is_empty(), "nothing to list yet");
        for n in 0..7 {
            let call = format!("acme-open report-{n}.html");
            serve::owner_asked::record(&mut s, "0b0b0b0b-1111-4222-8333-555555555555", "keep-windows-hidden", &call, "open the report", None);
        }
    }
    let lines = owner_asked_lines(&db, now);
    assert_eq!(lines.len(), 6, "{lines:?}");
    assert!(lines[0].starts_with("  NOTE: 'keep-windows-hidden' let this through") && lines[0].contains("report-6.html"), "newest first: {}", lines[0]);
    assert!(lines[0].contains("on the owner's words \"open the report\""), "{}", lines[0]);
    assert_eq!(lines[5], "  NOTE: 2 more call(s) were let through on your own words in the last 30 days");
    assert!(owner_asked_lines(&db, now + 31 * 86_400).is_empty(), "older than 30 days is not listed");
}
