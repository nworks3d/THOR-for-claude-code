use super::*;

#[test]
fn a_phrase_counts_only_where_it_begins_the_text_or_a_sentence() {
    let h = |text: &str| respond::haystack(text);
    for text in [
        "always run the tests",
        "Always run the tests first.",
        "ok. never push on a Friday",
        "Fine! Never push",
        "first line\nnever push",
        "- never push",
        "  * Never push",
        "1. never push",
        "2) never push",
        "\"never push\"",
        "- 1. never push",
    ] {
        assert!(phrase_begins_a_sentence(&h(text), if text.to_lowercase().contains("always") { "always " } else { "never " }), "{text}");
    }
    for text in ["it always works", "I never saw that", "the build never passes", "e.g. it never passes", "no never", "1.5 never"] {
        let phrase = if text.contains("always") { "always " } else { "never " };
        assert!(!phrase_begins_a_sentence(&h(text), phrase), "{text}");
    }
    assert!(!phrase_begins_a_sentence("anything", ""));
}

#[test]
fn an_entry_without_the_field_reads_its_phrases_anywhere_and_an_unknown_field_is_ignored() {
    let plain = r#"[{"id":"w","tier":"warn","any_of":["always "],"none_of":["?"],"future_field":1}]"#;
    let anchored = r#"[{"id":"w","tier":"warn","any_of":["always "],"at_sentence_start":true,"none_of":["?"]}]"#;
    assert!(decide_capture(Some(plain), "it always works").is_some());
    assert!(decide_capture(Some(anchored), "it always works").is_none());
    assert!(decide_capture(Some(anchored), "Always run the tests").is_some());
    assert!(decide_capture(Some(anchored), "Always run the tests?").is_none(), "none_of still applies");
}

/// Synthetic rulebook, generic content only (no real session text - see
/// the workspace-level constraint on private data in test fixtures).
/// Mirrors the terms SPEC-ENFORCEMENT.md 2.1 names as examples.
const RULEBOOK: &str = r#"[
      {"id":"decision-generic","tier":"block",
       "any_of":["from now on","vanaf nu","never again","nooit meer","voortaan","always ","altijd ","the new rule"],
       "none_of":["any_of","for example","bijvoorbeeld","als voorbeeld","?"]},
      {"id":"style-color","tier":"block",
       "any_of":["the new primary color","de nieuwe huisstijl"],
       "none_of":["any_of","for example","bijvoorbeeld","als voorbeeld","?"]},
      {"id":"decision-soft","tier":"warn",
       "any_of":["i would prefer","ik wil liever","beter is"],
       "none_of":["any_of","?"]}
    ]"#;

fn fresh_marker(prompt: &str, seq_at_flag: i64) -> Marker {
    Marker {
        prompt: prompt.to_string(),
        seq_at_flag,
        blocked_once: false,
        tier: None,
        quote: String::new(),
        rule_id: String::new(),
        house_style: false,
        provisional_tier: None,
        provisional_quote: String::new(),
        provisional_rule_id: String::new(),
        flagged_unix: 0,
    }
}

/// A marker with a provisional (C1 rulebook, not yet judge-confirmed)
/// signal - what C1 would actually write when `RULEBOOK` matches the
/// prompt, before this turn's Stop has run at all.
fn provisional_marker(prompt: &str, seq_at_flag: i64) -> Marker {
    let mut marker = fresh_marker(prompt, seq_at_flag);
    let provisional = decide_capture(Some(RULEBOOK), prompt).expect("test prompt must match RULEBOOK");
    marker.provisional_tier = Some(provisional.tier);
    marker.provisional_quote = provisional.quote;
    marker.provisional_rule_id = provisional.rule_id;
    marker
}

fn judged_marker(decision: &FlagDecision, seq_at_flag: i64) -> Marker {
    // What decide_stop's own return would look like right before a
    // Block - used by tests that want to hand-craft "already blocked
    // once" or C3 states without going through decide_stop first.
    Marker {
        prompt: String::new(),
        seq_at_flag,
        blocked_once: false,
        tier: Some(decision.tier),
        quote: decision.quote.clone(),
        rule_id: decision.rule_id.clone(),
        house_style: decision.house_style,
        provisional_tier: None,
        provisional_quote: String::new(),
        provisional_rule_id: String::new(),
        flagged_unix: 0,
    }
}

// ---------------------------------------------------------- C1 (flag)

/// The marker file's text after `session_id` was flagged on top of `existing`.
fn flagged_at(existing: Option<&str>, session_id: &str, prompt: &str, seq: i64, rulebook: Option<&str>, now: i64) -> Option<String> {
    let mut markers = existing.map(read_markers).unwrap_or_default();
    flag_marker(&mut markers, session_id, prompt, seq, rulebook, now);
    serde_json::to_string(&markers).ok()
}

fn flagged(existing: Option<&str>, session_id: &str, prompt: &str, seq: i64, rulebook: Option<&str>) -> Option<String> {
    flagged_at(existing, session_id, prompt, seq, rulebook, crate::time::now_unix())
}

/// Why: session keying is wrong and one session's
/// flagged prompt leaks into (or is read by) an unrelated session.
#[test]
fn a_marker_from_another_session_is_ignored() {
    let text =
        flagged(None, "session-a", "from now on always run the linter first", 5, Some(RULEBOOK))
            .unwrap();
    let markers = read_markers(&text);
    assert!(!markers.contains_key("session-b"), "session-b must see no marker at all");
    let a = markers.get("session-a").expect("session-a must see its own marker");
    assert!(a.tier.is_none(), "a freshly flagged marker must carry no AUTHORITATIVE verdict yet");
    assert_eq!(a.prompt, "from now on always run the linter first");
}

/// A secret typed in a prompt is not kept in the marker file.
#[test]
fn a_secret_in_a_prompt_is_blanked_in_the_marker() {
    let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));
    let text = flagged(None, "s1", &format!("from now on always log in with {token} first"), 5, None).unwrap();
    assert!(!text.contains(&token), "{text}");
    assert!(read_markers(&text)["s1"].prompt.contains("always log in with"), "the rest of the prompt is kept: {text}");
}

/// `capture-owed.json` only grew (64 sessions,
/// 54 KB). A marker older than 30 days goes when the file is next written;
/// one written before the clock existed gets its clock started then.
#[test]
fn markers_older_than_thirty_days_are_dropped_when_the_file_is_written() {
    let day = 86_400;
    let now = 100 * day;
    let old = Marker { flagged_unix: now - 31 * day, ..fresh_marker("old", 1) };
    let recent = Marker { flagged_unix: now - 29 * day, ..fresh_marker("recent", 2) };
    let legacy = fresh_marker("legacy", 3);
    assert_eq!(legacy.flagged_unix, 0, "fixture sanity: written before the clock existed");
    let existing: HashMap<String, Marker> =
        [("old".to_string(), old), ("recent".to_string(), recent), ("legacy".to_string(), legacy)].into();
    let text = serde_json::to_string(&existing).unwrap();

    let written = flagged_at(Some(&text), "new", "from now on always run the linter first", 9, Some(RULEBOOK), now).unwrap();
    let markers = read_markers(&written);
    let mut kept: Vec<&str> = markers.keys().map(String::as_str).collect();
    kept.sort();
    assert_eq!(kept, ["legacy", "new", "recent"], "the 31-day-old marker is gone");
    assert_eq!(markers["legacy"].flagged_unix, now, "its 30 days start now");
    assert_eq!(markers["new"].flagged_unix, now);
    // Thirty days later the legacy marker goes too.
    let later = flagged_at(Some(&written), "x", "ordinary request", 10, None, now + 31 * day).unwrap();
    let markers = read_markers(&later);
    assert!(!markers.contains_key("legacy") && !markers.contains_key("recent") && markers.contains_key("x"), "{:?}", markers.keys());
}

/// C1 never decides whether turn end may block - it records ANY
/// non-empty prompt, including one that would never match any rulebook
/// rule at all. This is the whole point: the judge, not a keyword match,
/// decides the AUTHORITATIVE verdict at Stop.
#[test]
fn c1_records_every_prompt_unconditionally_with_no_authoritative_verdict() {
    let text =
        flagged(None, "s1", "please fix the failing test in parser.rs", 3, Some(RULEBOOK)).unwrap();
    let marker = read_markers(&text).remove("s1").unwrap();
    assert!(marker.tier.is_none());
    assert_eq!(marker.seq_at_flag, 3);
    assert!(!marker.blocked_once);
    assert!(marker.provisional_tier.is_none(), "no rulebook rule fires on this ordinary work request either");
}

/// C1 DOES store a cheap, immediate PROVISIONAL signal from the rulebook
/// - so C3 has something to warn on within the same
///   turn - but that signal never reaches the AUTHORITATIVE `tier` field,
///   which stays `None` until Stop actually judges this prompt.
#[test]
fn c1_stores_a_provisional_rulebook_tier_but_never_an_authoritative_one() {
    let text = flagged(
        None,
        "s1",
        "from now on always run the linter first",
        5,
        Some(RULEBOOK),
    )
    .unwrap();
    let marker = read_markers(&text).remove("s1").unwrap();
    assert!(marker.tier.is_none(), "the AUTHORITATIVE tier is Stop's alone to set");
    assert_eq!(marker.provisional_tier, Some(Tier::Block), "the cheap rulebook match must be recorded");
    assert_eq!(marker.provisional_rule_id, "decision-generic");
    assert!(marker.provisional_quote.contains("from now on always run the linter first"));
}

/// A missing/broken rulebook at C1 time yields no provisional signal
/// either - fail-open, same stance as everywhere else here.
#[test]
fn a_missing_rulebook_at_c1_yields_no_provisional_signal() {
    let text =
        flagged(None, "s1", "from now on always run the linter first", 5, None).unwrap();
    let marker = read_markers(&text).remove("s1").unwrap();
    assert!(marker.provisional_tier.is_none());
}

// ------------------------------------------------- the fallback matcher

/// Why: the fallback
/// rulebook, on its own, ever ends a turn. Measured false-block rate
/// (11.4%, the frozen hold-out) rules this out - the fallback path
/// may WARN, but its `FlagDecision` must never carry `Tier::Block`, even
/// though the underlying rulebook JSON tags this exact rule "block".
#[test]
fn the_fallback_path_can_warn_but_never_block() {
    let decision = fallback_decision(Some(RULEBOOK), "from now on always run the linter first")
        .expect("a real rulebook match must still be reported");
    assert_eq!(decision.tier, Tier::Warn, "the fallback must never reach Block, whatever the rulebook says");

    let style = fallback_decision(Some(RULEBOOK), "the new primary color is now used everywhere").unwrap();
    assert_eq!(style.tier, Tier::Warn);

    // A genuine warn-tier rulebook rule stays Warn, as it always did.
    let soft = fallback_decision(Some(RULEBOOK), "i would prefer we ran the linter first").unwrap();
    assert_eq!(soft.tier, Tier::Warn);
}

/// Fail-open: no rulebook, unreadable rulebook, or an empty rulebook all
/// yield no fallback decision - never a guess, never a crash.
#[test]
fn a_missing_or_broken_capture_rulebook_yields_no_fallback() {
    let prompt = "from now on always run the linter first";
    assert!(fallback_decision(None, prompt).is_none());
    assert!(fallback_decision(Some("{ not json"), prompt).is_none());
    assert!(fallback_decision(Some("[]"), prompt).is_none());
}

/// A question about a rulebook trigger phrase is still not a match -
/// unchanged matcher semantics, now feeding the fallback instead of a
/// direct block.
#[test]
fn a_question_about_a_rule_still_does_not_match() {
    assert!(decide_capture(Some(RULEBOOK), "should we agree that from now on we always run the linter first?")
        .is_none());
}

// --------------------------------------------------- the judge verdict

/// Why: a BLOCK verdict from the judge is silently
/// dropped, or its citation never reaches the block reason a person (or
/// the model) actually sees.
#[test]
fn a_judge_block_verdict_carries_its_citation_into_the_block_reason() {
    let decision = from_judge_verdict(JudgeVerdict::Block(
        "from now on always run the linter first".to_string(),
    ))
    .expect("a Block verdict must produce a decision");
    assert_eq!(decision.tier, Tier::Block);
    assert_eq!(decision.rule_id, JUDGE_RULE_ID);
    assert!(!decision.house_style, "the judge has no notion of house-style");

    let marker = fresh_marker("from now on always run the linter first", 5);
    let (verdict, next) = decide_stop(&marker, false, Some(&decision));
    match verdict {
        StopVerdict::Block(reason) => {
            assert!(reason.contains("from now on always run the linter first"), "{reason}");
            assert!(reason.contains(JUDGE_RULE_ID), "{reason}");
        }
        StopVerdict::Allow => panic!("a judge Block on an unpaid debt must block turn end"),
    }
    assert_eq!(next.and_then(|m| m.tier), Some(Tier::Block));
}

/// A judge WARN verdict never blocks - same as a fallback warn always
/// did.
#[test]
fn a_judge_warn_verdict_never_blocks() {
    let decision = from_judge_verdict(JudgeVerdict::Warn("maybe a rule, unclear".to_string())).unwrap();
    assert_eq!(decision.tier, Tier::Warn);
    let marker = fresh_marker("maybe a rule, unclear", 5);
    let (verdict, next) = decide_stop(&marker, false, Some(&decision));
    assert_eq!(verdict, StopVerdict::Allow);
    assert!(next.is_none());
}

/// An ALLOW verdict carries nothing to capture at all.
#[test]
fn a_judge_allow_verdict_yields_no_decision() {
    assert!(from_judge_verdict(JudgeVerdict::Allow).is_none());
}

// -------------------------------------------------------------- C2/Stop

/// Why: the owner states a durable decision, the
/// model never calls remember/revise, and the turn ends with the
/// decision living nowhere but the transcript - now decided by the
/// judge rather than a keyword match.
#[test]
fn a_stated_decision_that_was_never_recorded_blocks_turn_end() {
    let decision = from_judge_verdict(JudgeVerdict::Block("hard rule: no raw sql string concat".to_string()))
        .unwrap();
    let marker = fresh_marker("hard rule: no raw sql string concat, ever", 5);
    let (verdict, next) = decide_stop(&marker, false, Some(&decision));
    assert!(matches!(verdict, StopVerdict::Block(_)));
    assert_eq!(next.map(|m| m.blocked_once), Some(true));
}

/// Why: the owner DOES record the decision (a
/// remember/revise landed after the flag), but the guard still blocks
/// because it never checked whether the debt was paid - and this must
/// hold EVEN WHEN the judge itself says BLOCK: the store-sequence check
/// governs, not the judge (SPEC's own explicit test case).
#[test]
fn an_already_recorded_decision_does_not_block_even_when_the_judge_says_block() {
    let decision =
        from_judge_verdict(JudgeVerdict::Block("from now on always run the linter first".to_string())).unwrap();
    let marker = fresh_marker("from now on always run the linter first", 5);
    // debt_paid = true: a fact_created/fact_revised landed since seq_at_flag.
    let (verdict, next) = decide_stop(&marker, true, Some(&decision));
    assert_eq!(verdict, StopVerdict::Allow, "a paid debt must win over any judge verdict");
    assert!(next.is_none(), "a paid debt must clear the marker");
}

/// The same flag never blocks twice (SPEC 2.2 point 5) - defensive: under
/// this design `decide_stop` runs at most once per turn, but the
/// invariant must still hold if it were ever invoked again against a
/// marker that already spent its one block.
#[test]
fn the_same_flag_never_blocks_twice() {
    let decision = from_judge_verdict(JudgeVerdict::Block("from now on always run the linter first".into())).unwrap();
    let marker = fresh_marker("from now on always run the linter first", 5);
    let (first, next) = decide_stop(&marker, false, Some(&decision));
    assert!(matches!(first, StopVerdict::Block(_)));
    let already_blocked = next.expect("a block must keep the marker with blocked_once flipped");
    assert!(already_blocked.blocked_once);
    let (second, next2) = decide_stop(&already_blocked, false, Some(&decision));
    assert_eq!(second, StopVerdict::Allow, "a flag that already blocked once must never block again");
    assert!(next2.is_none());
}

/// No classification at all (no judge configured AND the fallback found
/// nothing either) must never block - this is the "no config, no
/// rulebook match, on real uncertainty: silence" end of the ladder.
#[test]
fn no_classification_at_all_never_blocks() {
    let marker = fresh_marker("please fix the failing test in parser.rs", 5);
    let (verdict, next) = decide_stop(&marker, false, None);
    assert_eq!(verdict, StopVerdict::Allow);
    assert!(next.is_none());
}

// ------------------------------------------------- capture mode selection

/// Why: self mode is meant to be the new default the
/// moment no judge is configured - if this silently stayed on the old
/// judge-only behavior instead, the whole point of this task (a working
/// default on a machine where the judge transport is too costly to run)
/// would be lost.
#[test]
fn self_mode_is_the_default_when_no_judge_config_is_present() {
    assert_eq!(resolve_capture_mode(None, false), CaptureMode::SelfAdjudicate);
    assert_eq!(resolve_capture_mode(Some("{ not json"), false), CaptureMode::SelfAdjudicate);
    assert_eq!(resolve_capture_mode(Some("{}"), false), CaptureMode::SelfAdjudicate, "no mode key at all");
}

/// Why: a real, usable judge transport being
/// silently ignored in favor of the new self-adjudicate default - every
/// existing deployment that only ever wrote `guard-judge-config.json`
/// (and never knew mode selection existed) must keep using the judge,
/// unchanged, with no mode file of its own.
#[test]
fn a_configured_judge_still_wins_over_self_mode() {
    assert_eq!(resolve_capture_mode(None, true), CaptureMode::Judge);
    assert_eq!(resolve_capture_mode(Some("{ not json"), true), CaptureMode::Judge);
}

/// `off` can only ever be reached through an explicit mode config -
/// there is no other signal that could ever mean "disable the guard".
#[test]
fn off_is_only_ever_reached_through_an_explicit_mode_config() {
    assert_eq!(resolve_capture_mode(Some(r#"{"mode":"off"}"#), false), CaptureMode::Off);
    assert_eq!(resolve_capture_mode(Some(r#"{"mode":"off"}"#), true), CaptureMode::Off, "off wins even over a real judge");
}

/// An explicit mode config can force EITHER of the other two modes as
/// well, overriding what the judge-configured signal alone would pick -
/// useful for a side-by-side comparison without deleting the judge
/// config.
#[test]
fn an_explicit_mode_config_overrides_the_inferred_default_either_direction() {
    assert_eq!(resolve_capture_mode(Some(r#"{"mode":"self"}"#), true), CaptureMode::SelfAdjudicate);
    assert_eq!(resolve_capture_mode(Some(r#"{"mode":"judge"}"#), false), CaptureMode::Judge);
}

/// Fail-open: an unrecognized mode string is treated exactly like a
/// missing mode config, never a guess and never a panic.
#[test]
fn an_unrecognized_mode_string_falls_through_to_the_default() {
    assert!(parse_mode_config(r#"{"mode":"maybe"}"#).is_none());
    assert_eq!(resolve_capture_mode(Some(r#"{"mode":"maybe"}"#), false), CaptureMode::SelfAdjudicate);
}

// ------------------------------------------------------ self-adjudicate

/// Why: a capture is owed (C1's own rulebook match
/// is on record) and unpaid, but self-adjudicate mode never hands the
/// judgment back to the assistant at all - the entire mechanism this
/// mode exists to provide.
#[test]
fn self_adjudicate_mode_blocks_once_when_a_capture_is_owed() {
    let marker = provisional_marker("from now on always run the linter first", 5);
    let (verdict, next) = decide_self_adjudicate(&marker, false);
    match verdict {
        StopVerdict::Block(reason) => {
            assert!(reason.contains("from now on always run the linter first"), "{reason}");
            assert!(reason.contains("owner may have just stated a NEW durable decision"), "{reason}");
            assert!(reason.contains("If not"), "dismissal must be offered, not just recording: {reason}");
        }
        StopVerdict::Allow => panic!("an owed, unpaid capture must block once in self-adjudicate mode"),
    }
    let next = next.expect("a block must keep the marker with blocked_once flipped");
    assert!(next.blocked_once);
    assert!(next.tier.is_none(), "self mode must never fill in the AUTHORITATIVE (judge-only) tier");
}

/// Why: the same flag blocks the turn over and over,
/// every time Stop happens to run again - the exact "one block per flag,
/// ever" invariant `decide_stop` already upholds for the judge path, now
/// required for self-adjudicate mode too.
#[test]
fn self_adjudicate_mode_never_blocks_twice_for_the_same_flag() {
    let marker = provisional_marker("from now on always run the linter first", 5);
    let (first, next) = decide_self_adjudicate(&marker, false);
    assert!(matches!(first, StopVerdict::Block(_)));
    let already_blocked = next.expect("a block must keep the marker");
    assert!(already_blocked.blocked_once);
    let (second, next2) = decide_self_adjudicate(&already_blocked, false);
    assert_eq!(second, StopVerdict::Allow, "a flag that already blocked once must never block again");
    assert!(next2.is_none());
}

/// Why: an already-recorded decision
/// remember/revise landed since the flag) still gets re-litigated in
/// self-adjudicate mode, asking the assistant to justify something it
/// already did.
#[test]
fn a_paid_debt_never_blocks_even_in_self_adjudicate_mode() {
    let marker = provisional_marker("from now on always run the linter first", 5);
    let (verdict, next) = decide_self_adjudicate(&marker, true);
    assert_eq!(verdict, StopVerdict::Allow, "a paid debt must win over self-adjudicate mode too");
    assert!(next.is_none(), "a paid debt must clear the marker");
}

/// No rulebook signal at all (C1's own match never fired) must never
/// block in self-adjudicate mode either - on real uncertainty, silence.
#[test]
fn no_provisional_signal_never_blocks_in_self_adjudicate_mode() {
    let marker = fresh_marker("please fix the failing test in parser.rs", 5);
    let (verdict, next) = decide_self_adjudicate(&marker, false);
    assert_eq!(verdict, StopVerdict::Allow);
    assert!(next.is_none());
}

/// THE INSTRUMENT ITSELF: the self-adjudicate block message must always
/// carry the exact matched phrase, whatever it is - the assistant is
/// asked to judge the SAME text the trigger fired on, not a paraphrase.
#[test]
fn the_self_adjudicate_message_always_contains_the_quoted_phrase() {
    for quote in [
        "from now on always run the linter first",
        "de nieuwe huisstijl is voortaan blauw",
        "a phrase with \"nested quotes\" in it",
    ] {
        let reason = self_adjudicate_block_reason(quote);
        assert!(reason.contains(quote), "message must quote the phrase verbatim: {reason}");
    }
}

/// Why: the QUOTED-RULE pollution class
/// (the wide-trigger pollution measurement: 28.6% on n=7, and 50% on n=2 in
/// the self-judging measurement - the single sharpest, most consistent
/// pollution source at both trigger widths) - the owner citing
/// an already-existing rule mistaken for the owner stating a NEW one.
/// The message must explicitly exclude this case.
#[test]
fn the_self_adjudicate_message_excludes_quoted_and_already_known_rules() {
    assert!(SELF_ADJUDICATE_MESSAGE.contains("genuinely new"));
    assert!(SELF_ADJUDICATE_MESSAGE.to_ascii_lowercase().contains("quoting"));
    assert!(SELF_ADJUDICATE_MESSAGE.to_ascii_lowercase().contains("already exists"));
}

/// Why: the second, distinct pollution mechanism
/// the wide-trigger pollution measurement surfaced (`B057`/`B058`, non-normative-trigger,
/// 20% pollution in that class) - the assistant correctly judges "not a
/// durable decision" and then records something ANYWAY, reasoning from
/// its own unrelated standing capture rules rather than the narrow
/// question this note actually asks. The message must scope itself
/// explicitly to one phrase, one question - never a general invitation to
/// run any other capture habit.
#[test]
fn the_self_adjudicate_message_scopes_the_question_narrowly() {
    assert!(SELF_ADJUDICATE_MESSAGE.contains("one narrow question"));
    assert!(SELF_ADJUDICATE_MESSAGE.to_ascii_lowercase().contains("not a cue"));
}

// -------------------------------------------------------------------- C3

/// Why: (C3 narrowness): ordinary maintenance edits
/// to CLAUDE.md get treated as owed even when nothing is, turning
/// routine work into a nag.
#[test]
fn an_edit_to_claude_md_without_an_owed_capture_is_not_touched() {
    assert_eq!(
        sink_verdict(None, false, Some("C:/project/CLAUDE.md")),
        SinkVerdict::Allow,
        "no owed capture must mean no block and no warn, no matter the file"
    );
}

/// A freshly flagged marker with NEITHER an authoritative NOR a
/// provisional signal (C1 just ran, the prompt matched no rulebook rule
/// at all, Stop has not judged it yet) must never be treated as owed by
/// C3 - on real uncertainty, this guard stays silent rather than
/// guessing.
#[test]
fn a_marker_with_no_signal_at_all_never_touches_a_sink_write() {
    let marker = fresh_marker("please fix the failing test in parser.rs", 5);
    assert_eq!(sink_verdict(Some(&marker), false, Some("C:/project/CLAUDE.md")), SinkVerdict::Allow);
}

/// Why: before Stop has judged
/// anything this turn, C1's own cheap rulebook match is ALREADY in the
/// marker as `provisional_tier` - this is what lets C3 act WITHIN the
/// same turn again, rather than only after that turn's Stop. It may
/// only ever WARN, never block: same rulebook, same 11.4%
/// false-block rate.
#[test]
fn c3_only_warns_when_the_tier_came_from_the_rulebook() {
    let marker = provisional_marker("from now on always run the linter first", 5);
    assert!(marker.tier.is_none(), "Stop has not run yet in this scenario");
    match sink_verdict(Some(&marker), false, Some("C:/project/CLAUDE.md")) {
        SinkVerdict::Warn(reason) => {
            assert!(reason.contains("from now on always run the linter first"), "{reason}");
            assert!(reason.contains("not yet confirmed by the judge"), "{reason}");
        }
        other => panic!("a provisional (rulebook-only) Block must WARN, never block or stay silent: {other:?}"),
    }
}

/// The other half of C3's restoration: an owed, unpaid capture whose
/// AUTHORITATIVE tier came from an ACTUAL judge verdict DOES block a
/// mirror-sink edit, but never an edit to an unrelated file.
#[test]
fn an_owed_judge_decided_capture_blocks_only_the_mirror_sink_not_any_file() {
    let decision = from_judge_verdict(JudgeVerdict::Block("from now on always run the linter first".into())).unwrap();
    let marker = judged_marker(&decision, 5);
    assert!(matches!(
        sink_verdict(Some(&marker), false, Some("C:/project/CLAUDE.md")),
        SinkVerdict::Block(_)
    ));
    assert!(matches!(
        sink_verdict(Some(&marker), false, Some("C:/project/decisions/2026-08-05.md")),
        SinkVerdict::Block(_)
    ));
    assert_eq!(
        sink_verdict(Some(&marker), false, Some("C:/project/src/lib.rs")),
        SinkVerdict::Allow,
        "an ordinary source file must never be caught by this guard"
    );
}

/// A `Warn` tier marker (from the judge, or the Stop-time fallback) never
/// reaches a C3 block either - only an ACTUAL judge `Block` is owed
/// strongly enough to gate a sink write, and this must hold even when a
/// provisional signal is absent.
#[test]
fn a_warn_tier_marker_never_blocks_a_sink_write() {
    let decision = from_judge_verdict(JudgeVerdict::Warn("maybe a rule".into())).unwrap();
    let marker = judged_marker(&decision, 5);
    assert_eq!(sink_verdict(Some(&marker), false, Some("C:/project/CLAUDE.md")), SinkVerdict::Allow);
}

/// A paid debt silences C3 even when a provisional Block is still on
/// record - the moment the decision is actually recorded, nothing is
/// owed any more, provisional or not.
#[test]
fn a_paid_debt_silences_even_a_provisional_sink_warning() {
    let marker = provisional_marker("from now on always run the linter first", 5);
    assert_eq!(sink_verdict(Some(&marker), true, Some("C:/project/CLAUDE.md")), SinkVerdict::Allow);
}

// ---------------------------------------------------------------- C4

/// C4 (SPEC-ENFORCEMENT.md 2.4): a house-style capture's block reason
/// carries the extra pointer-not-value sentence when the FALLBACK
/// decided it (the judge never sets house_style - see
/// `from_judge_verdict`).
#[test]
fn a_house_style_fallback_capture_names_the_pointer_not_the_value() {
    let decision = fallback_decision(Some(RULEBOOK), "the new primary color is now used everywhere").unwrap();
    assert!(decision.house_style, "a style- rule must be flagged house_style");
    let marker = fresh_marker("the new primary color is now used everywhere", 5);
    let (verdict, _) = decide_stop(&marker, false, Some(&decision));
    // The fallback is Warn-only, so this never blocks - but the pointer
    // sentence still needs to work correctly when constructed directly,
    // in case a future surface prints a Warn reason from the same data.
    assert_eq!(verdict, StopVerdict::Allow);
    let judged = judged_marker(&decision, 5);
    assert!(block_reason(&judged).contains("pointer"), "{}", block_reason(&judged));
}

/// Safety model test 11, independent of surface: every block reason this
/// guard can produce names the rule/source that fired AND the text that
/// triggered it - a block that cannot say why is a bug (SPEC-
/// ENFORCEMENT.md 1.1).
#[test]
fn every_block_reason_names_the_rule_and_the_trigger() {
    let marker = Marker {
        prompt: String::new(),
        tier: Some(Tier::Block),
        quote: "from now on always run the linter first".to_string(),
        seq_at_flag: 0,
        blocked_once: false,
        rule_id: JUDGE_RULE_ID.to_string(),
        house_style: false,
        provisional_tier: None,
        provisional_quote: String::new(),
        provisional_rule_id: String::new(),
        flagged_unix: 0,
    };
    let reason = block_reason(&marker);
    assert!(reason.contains(&marker.quote), "must name the trigger: {reason}");
    assert!(reason.contains(&marker.rule_id), "must name the rule: {reason}");

    let sink_reason = sink_block_reason(&marker);
    assert!(sink_reason.contains(&marker.quote), "must name the trigger: {sink_reason}");
    assert!(sink_reason.contains(&marker.rule_id), "must name the rule: {sink_reason}");
}

// ------------------------------------------------------------- support

/// debt_paid in isolation: only the two recording kinds pay it off; any
/// other kind of event in between (a delivery, a mark, a retract) does
/// not.
#[test]
fn debt_paid_only_on_a_declare_or_revise_event() {
    assert!(!debt_paid(&[]));
    assert!(!debt_paid(&[EventKind::ItemServed, EventKind::FactRetracted]));
    assert!(debt_paid(&[EventKind::ItemServed, EventKind::FactCreated]));
    assert!(debt_paid(&[EventKind::FactRevised]));
}

/// The quote is capped at 200 chars even for a very long matching line
/// (fallback path) or a very long judge citation (judge path).
#[test]
fn the_quote_is_trimmed_to_200_chars() {
    let long_tail = "x".repeat(400);
    let prompt = format!("from now on always {long_tail}");
    let decision = decide_capture(Some(RULEBOOK), &prompt).unwrap();
    assert!(decision.quote.chars().count() <= 200, "quote was {} chars", decision.quote.chars().count());

    let judge_decision = from_judge_verdict(JudgeVerdict::Block(long_tail)).unwrap();
    assert!(judge_decision.quote.chars().count() <= 200);
}

// ------------------------------------------------------------- rules that are ignored

#[test]
fn a_capture_entry_without_a_valid_tier_is_returned_with_its_reason() {
    let text = r#"[
      {"id":"ok","tier":"warn","any_of":["x"]},
      {"id":"odd-tier","tier":"loud","any_of":["y"]},
      {"any_of":["z"]}
    ]"#;
    let (rules, dropped) = parse_rulebook_checked(text);
    assert_eq!(rules.len(), 1);
    assert_eq!(
        dropped,
        vec![
            respond::DroppedRule { id: "odd-tier".to_string(), reason: respond::DROPPED_BAD_TIER },
            respond::DroppedRule { id: "(no id)".to_string(), reason: respond::DROPPED_BAD_TIER },
        ]
    );
}

#[test]
fn ignored_rules_reads_both_rulebooks_beside_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    assert!(ignored_rules(&db).is_empty(), "no rulebook files, nothing ignored");
    std::fs::write(respond::default_rulebook_path(&db), r#"[{"id":"r1","any_of":["a"]}]"#).unwrap();
    std::fs::write(default_rulebook_path(&db), r#"[{"id":"c1","tier":"nope"}]"#).unwrap();
    let ignored = ignored_rules(&db);
    assert_eq!(ignored.len(), 2);
    assert_eq!(
        ignored[0].line(),
        "[THOR] Rule r1 in guard-response-rulebook.json is ignored, because it has no reminder text."
    );
    assert_eq!(
        ignored[1].line(),
        "[THOR] Rule c1 in guard-capture-rulebook.json is ignored, because its tier is missing or is neither block nor warn."
    );
}

/// The wide trigger set an owner can copy over `guard-capture-rulebook.json` is a real, loadable
/// rulebook: every entry is kept and it triggers on more phrases than the compiled-in narrow one.
#[test]
fn the_wide_trigger_example_is_a_loadable_rulebook_wider_than_the_default() {
    let wide = include_str!("../../../guard-capture-trigger-wide.example.json");
    let (rules, dropped) = parse_rulebook_checked(wide);
    assert!(dropped.is_empty(), "{dropped:?}");
    let phrases = |rules: &[CaptureRule]| rules.iter().map(|r| r.any_of.len()).sum::<usize>();
    let narrow = parse_rulebook(NARROW_TRIGGER_DEFAULT);
    assert!(!rules.is_empty() && phrases(&rules) > phrases(&narrow), "{} vs {}", phrases(&rules), phrases(&narrow));
}
