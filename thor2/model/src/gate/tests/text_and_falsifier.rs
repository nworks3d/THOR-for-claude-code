use super::*;

// --------------------------------------------------------- ground 4

#[test]
fn a_rule_over_300_chars_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.text = "x".repeat(301);
    assert!(declare(&item).is_err());
}

#[test]
fn an_orientation_over_300_chars_is_refused() {
    let mut item = base(Kind::Orientation);
    item.bindings = vec![Binding::Always];
    item.text = "x".repeat(301);
    assert!(declare(&item).is_err());
}

#[test]
fn a_rule_at_exactly_300_chars_is_accepted() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.text = "x".repeat(300);
    assert!(declare(&item).is_ok());
}

// THE FRICTION THESE NAME, measured across three independent sessions on
// About seventeen rewrites in one day against the refusal
// below (eleven in one session, two in another, four here - two of those
// four over by exactly one and two characters), every one a full round
// trip of compose, get refused, count by hand, reword, resend.

/// A writer one character over must read that plainly, not subtract 300
/// from the length itself to find it out.
#[test]
fn a_text_one_character_over_names_the_exact_overflow() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.text = "x".repeat(MAX_TEXT_CHARS + 1);
    let err = declare(&item).expect_err("one character over the limit is still over it");
    assert!(err.problem.contains("one character over"), "{}", err.problem);
}

/// The number must not read as an arbitrary rule, or it gets
/// fought instead of designed around: it is one note's exact share of a
/// four-note, 1200-character served block (`serve::render::
/// MAX_BLOCK_CHARS`), and the refusal now says so.
#[test]
fn the_char_limit_refusal_says_why_the_number_is_what_it_is() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.text = "x".repeat(MAX_TEXT_CHARS + 1);
    let err = declare(&item).expect_err("one character over the limit is still over it");
    assert!(err.problem.contains(&format!("holds {MAX_ITEMS} of them")), "{}", err.problem);
    assert!(err.problem.contains(&format!("{MAX_TEXT_CHARS} is its share of that budget")), "{}", err.problem);
}

/// Far over the limit AND a single sentence (no ". " anywhere) - the
/// far-over gate alone already rules the hint out, and this proves the
/// single-sentence path never sneaks a fabricated cut past it either.
#[test]
fn a_text_far_over_with_one_sentence_claims_no_cut() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.text = "y".repeat(MAX_TEXT_CHARS + 200);
    let err = declare(&item).expect_err("200 over is still over the limit");
    assert!(!err.fix.contains("sentence"), "no cut of any kind may be claimed here: {}", err.fix);
}

/// The cheapest-cut hint's own two numbers, checked against a text built
/// so both are known ahead of the call: 250 filler characters, ". ", 80
/// more, a closing period - 333 characters total (33 over the limit,
/// inside the fifth). Dropping the last sentence ("B" x80 plus its own
/// period = 81 characters) should leave the "A" run plus its period, 251
/// characters.
#[test]
fn the_last_sentence_hint_reports_the_right_resulting_length() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    let first = "A".repeat(250);
    let last = "B".repeat(80);
    item.text = format!("{first}. {last}.");
    assert_eq!(item.text.chars().count(), 333, "fixture sanity");
    let err = declare(&item).expect_err("333 characters is over the limit");
    assert!(err.fix.contains("last sentence is 81 characters"), "{}", err.fix);
    assert!(err.fix.contains("lands the text at 251 characters"), "{}", err.fix);
}

/// Past a fifth over the limit, the hint must disappear entirely, even
/// when the text plainly has several sentences it could cut - past that
/// point the honest fix is "shorten it", and naming a last sentence that
/// saves a few percent of a 600-character text is not a one-edit fix.
#[test]
fn a_text_far_over_the_fifth_does_not_get_the_hint() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    let first = "A".repeat(300);
    let last = "B".repeat(300);
    item.text = format!("{first}. {last}.");
    let err = declare(&item).expect_err("603 characters is over the limit");
    assert!(!err.fix.contains("cheapest cut"), "{}", err.fix);
}

/// Inside the fifth but genuinely one sentence: the fix must say so
/// plainly instead of pretending there is a whole sentence to drop.
#[test]
fn a_text_within_the_fifth_with_one_sentence_says_so_instead_of_a_cut() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.text = "z".repeat(MAX_TEXT_CHARS + 20);
    let err = declare(&item).expect_err("20 over is still over the limit");
    assert!(err.fix.contains("this text is one sentence"), "{}", err.fix);
    assert!(!err.fix.contains("lands the text at"), "no cut length may be invented: {}", err.fix);
}

// --------------------------------------------------------- ground 5

#[test]
fn an_unknown_action_name_is_refused() {
    let err = parse_moment("yolo").unwrap_err();
    assert!(err.problem.contains("yolo"));
    assert!(err.fix.contains("publish"), "names a real action to use instead: {}", err.fix);
}

#[test]
fn parse_moment_accepts_every_known_action_remember_included() {
    // The defect this prevents: a new Action variant landing in the
    // intent crate but staying refused here anyway - e.g. an allowlist
    // copied from ALL_ACTIONS by hand instead of parsing through
    // Action::from_str. Loops every known action, Remember included, so
    // a future variant added the same way is covered automatically
    // without anyone remembering to add a case for it here.
    for action in intent::ALL_ACTIONS {
        let result = parse_moment(action.as_str());
        assert!(result.is_ok(), "{action} should be accepted as a moment binding, like every other known action");
    }
}

#[test]
fn a_rule_bound_to_the_remember_moment_is_accepted() {
    // The defect this prevents: the write gate special-casing which
    // actions a Rule may bind to, so a rule ABOUT how the memory itself
    // gets written could never reach a gate even though every other
    // action can. Goes through the full declare gate, not just
    // parse_moment, so a ground added later that inspects the binding's
    // action would be caught here too.
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Moment(Action::Remember)];
    assert!(declare(&item).is_ok());
}

// --------------------------------------------------------- ground 6

#[test]
fn a_lookup_without_key_is_refused() {
    let item = base(Kind::Lookup);
    assert!(declare(&item).is_err());
}

#[test]
fn a_lookup_with_key_is_accepted() {
    let mut item = base(Kind::Lookup);
    item.key = Some("release-checklist".to_string());
    assert!(declare(&item).is_ok());
}

// -------------------------------------------------------- ground 10

#[test]
fn a_rule_with_no_falsifier_is_refused() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.falsifier = None;
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("falsifier"), "names the missing field: {}", err.problem);
}

#[test]
fn an_orientation_with_no_falsifier_is_refused() {
    let mut item = base(Kind::Orientation);
    item.falsifier = None;
    assert!(declare(&item).is_err());
}

#[test]
fn a_blank_falsifier_is_refused_the_same_as_a_missing_one() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.falsifier = Some("   ".to_string());
    assert!(declare(&item).is_err(), "whitespace-only names nothing, same as no falsifier at all");
}

#[test]
fn a_rule_with_a_falsifier_is_accepted() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.falsifier = Some("the next force-push to main lands clean with nobody reverting it".to_string());
    assert!(declare(&item).is_ok());
}

#[test]
fn answering_no_lets_a_heavy_rule_in_exactly_as_it_is() {
    let mut item = base(Kind::Rule);
    item.bindings = vec![Binding::Always];
    item.severity = Some(Severity::Irreversible);
    item.tags = vec![format!(
        "{}an authorised 'git push' looks exactly like an unauthorised one",
        crate::store::NO_LITERAL_REASON_PREFIX
    )];
    assert!(
        declare(&item).is_ok(),
        "a rule with nothing literal to catch is legitimate - the tag records that it was asked"
    );
}

#[test]
fn a_report_needs_no_falsifier_it_already_has_an_expiry() {
    let mut item = base(Kind::Report);
    item.falsifier = None;
    item.expires = Some("2027-01-01".to_string());
    assert!(declare(&item).is_ok());
}

#[test]
fn a_lookup_needs_no_falsifier() {
    let mut item = base(Kind::Lookup);
    item.falsifier = None;
    item.key = Some("release-checklist".to_string());
    assert!(declare(&item).is_ok());
}

#[test]
fn a_chunk_needs_no_falsifier() {
    let mut item = base(Kind::Chunk);
    item.falsifier = None;
    assert!(declare(&item).is_ok());
}

// --------------------------------------------------------- ground 9 (falsifier half)

#[test]
fn a_revise_that_drops_the_falsifier_is_refused() {
    let mut existing = base(Kind::Report);
    existing.falsifier = Some("this incident happens again within a week".to_string());
    existing.expires = Some("2027-01-01".to_string());

    let mut updated = existing.clone();
    updated.falsifier = None;

    let err = revise(&existing, &updated).unwrap_err();
    assert!(err.problem.contains("falsifier"), "names the dropped field: {}", err.problem);
}

// --------------------------------------------------------- ground 9

#[test]
fn a_revise_that_drops_a_field_is_refused() {
    let mut existing = base(Kind::Orientation);
    existing.bindings = vec![Binding::Always];
    existing.tags = vec!["safety".to_string()];

    let mut updated = existing.clone();
    updated.tags = vec![];

    let err = revise(&existing, &updated).unwrap_err();
    assert!(err.problem.contains("tags"), "names the dropped field: {}", err.problem);
}

#[test]
fn a_revise_that_keeps_every_field_is_accepted() {
    let mut existing = base(Kind::Orientation);
    existing.bindings = vec![Binding::Always];
    existing.tags = vec!["safety".to_string()];

    let mut updated = existing.clone();
    updated.text = "do the thing, revised".to_string();

    assert!(revise(&existing, &updated).is_ok());
}
