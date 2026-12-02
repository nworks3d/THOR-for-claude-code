use super::*;
use intent::Action;
use model::item::{Item, Kind, TargetKind};

fn item(id: &str, kind: Kind, bindings: Vec<Binding>, project: Option<&str>) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind,
            text: format!("rule {id}"),
            bindings,
            severity: None,
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        },
    }
}

#[test]
fn a_global_always_item_is_served_regardless_of_the_current_project() {
    let c = item("g1", Kind::Rule, vec![Binding::Always], None);
    let hits = select(&[c], Some("thor2"));
    assert_eq!(hits.len(), 1);
}

#[test]
fn an_always_item_for_the_current_project_is_served() {
    let c = item("p1", Kind::Rule, vec![Binding::Always], Some("thor2"));
    let hits = select(&[c], Some("thor2"));
    assert_eq!(hits.len(), 1);
}

#[test]
fn an_always_item_scoped_to_a_different_project_is_never_served() {
    // Named after the defect it prevents: session start must never leak
    // another project's standing rules into this one's session.
    let c = item("other1", Kind::Rule, vec![Binding::Always], Some("some-other-project"));
    let hits = select(&[c], Some("thor2"));
    assert!(hits.is_empty(), "a different project's Always item must never appear here");
}

#[test]
fn with_no_current_project_only_global_always_items_are_served() {
    let global = item("g2", Kind::Rule, vec![Binding::Always], None);
    let scoped = item("p2", Kind::Rule, vec![Binding::Always], Some("thor2"));
    let hits = select(&[global, scoped], None);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "g2");
}

#[test]
fn an_item_bound_only_to_a_moment_is_never_served_here() {
    // The five surfaces never take each other's places: a Moment/Target
    // binding is surface 2/3's door, never surface 1's.
    let c = item("m1", Kind::Rule, vec![Binding::Moment(Action::Push)], None);
    let hits = select(&[c], None);
    assert!(hits.is_empty(), "a Moment-only binding must never be served by session start");
}

#[test]
fn an_item_bound_only_to_a_target_is_never_served_here() {
    let c = item(
        "t1",
        Kind::Rule,
        vec![Binding::Target { kind: TargetKind::Path, value: "src/main.rs".to_string() }],
        None,
    );
    let hits = select(&[c], None);
    assert!(hits.is_empty(), "a Target-only binding must never be served by session start");
}

#[test]
fn a_report_bound_always_never_reaches_session_start_even_bypassing_the_write_gate() {
    // The write gate already refuses a Report with a binding; this
    // constructs one directly (as if that check had never run) to prove
    // this surface is a second, independent lock on the door by KIND -
    // mirroring rank::rs's own `a_report_can_never_reach_a_gate_even_bypassing_the_write_gate`.
    let c = item("r1", Kind::Report, vec![Binding::Always], None);
    let hits = select(&[c], None);
    assert!(hits.is_empty(), "a Report must never be selected, gate or no gate");
}

#[test]
fn a_chunk_bound_always_never_reaches_session_start_even_bypassing_the_write_gate() {
    let c = item("k1", Kind::Chunk, vec![Binding::Always], None);
    let hits = select(&[c], None);
    assert!(hits.is_empty(), "a Chunk must never be selected, gate or no gate");
}

#[test]
fn session_start_never_caps_even_past_the_moment_surfaces_four_item_limit() {
    // "volledig, niet afgekapt" (CONTRACT.md): render::MAX_ITEMS (4) must
    // not apply here at all - ten items must all come back.
    let items: Vec<LiveItem> =
        (0..10).map(|i| item(&format!("i{i}"), Kind::Rule, vec![Binding::Always], None)).collect();
    let hits = select(&items, None);
    assert_eq!(hits.len(), 10, "session start must never cap, unlike the moment/prompt surfaces");
    let block = render(&hits).unwrap();
    for i in 0..10 {
        assert!(block.contains(&format!("rule i{i}")), "block must contain item i{i} verbatim: {block}");
    }
}

#[test]
fn no_always_items_renders_no_block() {
    assert!(render(&[]).is_none());
}

// ------------------------------------------------------------- framing

/// The defect this guards against: a standing rule is written as a
/// constraint on the OWNER's own behaviour ("never do X"), because that
/// is what a rule is FOR - a blank subagent (no project, no prior turns
/// to place it in) has no way to tell that apart from an actual task
/// instruction. Same requirement as `render::render_text`'s own guard
/// test; this surface must carry it too. See INJECTION-FRAMING.md for the
/// incident and `render::FRAMING_LINE`'s own doc comment for the argument.
#[test]
fn the_pushed_block_always_opens_with_the_framing_line() {
    let c = item("g1", Kind::Rule, vec![Binding::Always], None);
    let block = render(&select(&[c], None)).unwrap();
    assert!(
        block.starts_with(crate::render::FRAMING_LINE),
        "session start must open with the same framing line as every other surface: {block}"
    );
    let second_line = block.lines().nth(1).unwrap_or("");
    assert_eq!(second_line, "Standing rules for this session:", "{block}");
}

// ---------------------------------------------------------- falsifier

/// The defect this guards against: a second line per item on the surface
/// that fires at EVERY session start. Measured on the real store it took
/// the standing-rules block from about 1900 to 3700 characters, for a
/// benefit nothing has measured - in a system rebuilt because its blocks
/// were too noisy. The falsifier's value is at write time and on `get`;
/// see `render`'s own doc comment for the whole argument.
#[test]
fn a_falsifier_never_rides_along_on_the_pushed_block() {
    let mut c = item("f1", Kind::Rule, vec![Binding::Always], None);
    c.item.falsifier = Some("this stops holding once the store is retired".to_string());
    let hits = select(&[c], None);
    let block = render(&hits).unwrap();
    assert!(
        !block.contains("falsified by"),
        "an injection surface must not carry the falsifier: {block}"
    );
    assert!(
        !block.contains("this stops holding once the store is retired"),
        "and not its text under any other wording either: {block}"
    );
}

/// The item itself still renders whole, falsifier or not - the field is
/// invisible here, never a reason to drop or shorten a rule.
#[test]
fn the_rule_itself_is_rendered_whole_either_way() {
    let mut with = item("f1", Kind::Rule, vec![Binding::Always], None);
    with.item.falsifier = Some("some observation".to_string());
    let without = item("f2", Kind::Rule, vec![Binding::Always], None);
    assert_eq!(without.item.falsifier, None, "fixture sanity");

    let with_text = with.item.text.clone();
    let without_text = without.item.text.clone();
    let a = render(&select(&[with], None)).unwrap();
    let b = render(&select(&[without], None)).unwrap();
    assert!(a.contains(&with_text), "the rule text must survive: {a}");
    assert!(b.contains(&without_text), "the rule text must survive: {b}");
    assert_eq!(a.lines().count(), b.lines().count(), "same shape either way");
}

// -------------------------------------------------------------------- id

/// Why: a served fact carried no id at all, so an
/// assistant that noticed the fact was wrong had no way to correct it
/// directly - it had to guess search terms to find the item again first,
/// turning a one-call `revise` into three steps. Every shown item now
/// carries its id. Same defect `render::render_text` already closed for
/// the moment/prompt surfaces; this closes it here too.
#[test]
fn a_session_start_item_shows_its_id() {
    let c = item("g1", Kind::Rule, vec![Binding::Always], None);
    let block = render(&select(&[c], None)).unwrap();
    assert!(block.contains("g1"), "the block must carry the item's id: {block}");
}

/// Showing the id somewhere is not enough - it has to come out whole and
/// cleanly delimited, so an assistant can lift it out and pass it
/// straight to `revise`'s own `id` argument with no editing. Uses an id
/// shaped like a real one (a project prefix plus a colon, matching
/// `render.rs`'s own test of the same name) to prove the bracket, not
/// the id's own content, is what an assistant would split on.
#[test]
fn the_shown_id_is_in_a_form_that_can_be_passed_straight_to_revise() {
    let c = item("thor2:01ARZ3NDEKTSV4RRFFQ69G5FAV", Kind::Rule, vec![Binding::Always], None);
    let block = render(&select(&[c], None)).unwrap();
    assert!(
        block.contains("[thor2:01ARZ3NDEKTSV4RRFFQ69G5FAV]"),
        "the id must appear whole, inside brackets, exactly as `revise` expects it: {block}"
    );
}

/// THE CRITICAL DEFECT THIS PREVENTS: the id riding in on the item's own
/// text, so adding it silently shrinks how much of the fact's body is
/// delivered compared to before. This surface never truncates to begin
/// with (see `render`'s own doc comment: no `render::cap` in this path
/// at all, unlike the moment/prompt surfaces), so the id can only ever
/// be additive here - proven directly with a long body, distinct from
/// the id's own characters so a dropped body character could never hide
/// inside it.
#[test]
fn adding_the_id_never_shrinks_how_much_of_the_body_is_delivered() {
    let mut c = item("i0", Kind::Rule, vec![Binding::Always], None);
    c.item.text = "y".repeat(300);
    let long_text = c.item.text.clone();
    let block = render(&select(&[c], None)).unwrap();
    assert!(block.contains(&long_text), "the full 300-char body must still appear unmodified: {block}");
    assert!(block.contains("[i0]"), "and the id must appear alongside it, not instead of any of it: {block}");
}

// --------------------------------------------------- compact reminder

#[test]
fn a_compact_source_in_the_main_session_returns_the_reminder() {
    assert_eq!(compact_reminder(Some("compact"), false).as_deref(), Some(COMPACT_REMINDER));
}

#[test]
fn startup_resume_and_clear_sources_return_nothing() {
    for source in ["startup", "resume", "clear"] {
        assert!(
            compact_reminder(Some(source), false).is_none(),
            "source {source} must never return the reminder"
        );
    }
}

#[test]
fn a_missing_source_returns_nothing() {
    assert!(compact_reminder(None, false).is_none());
}

#[test]
fn an_unrecognised_source_returns_nothing() {
    assert!(compact_reminder(Some("something-future-claude-code-adds"), false).is_none());
}

#[test]
fn a_subagent_payload_never_returns_the_reminder_even_with_source_compact() {
    assert!(compact_reminder(Some("compact"), true).is_none());
}

#[test]
fn the_heaviest_standing_rules_come_first_and_none_is_left_out() {
    use model::item::Severity;
    let mut light = item("a-light", Kind::Orientation, vec![Binding::Always], None);
    let mut costly = item("b-costly", Kind::Rule, vec![Binding::Always], None);
    let mut hard = item("c-hard", Kind::Rule, vec![Binding::Always], None);
    let plain = item("d-plain", Kind::Orientation, vec![Binding::Always], None);
    costly.item.severity = Some(Severity::Costly);
    hard.item.severity = Some(Severity::Irreversible);
    light.item.severity = Some(Severity::HouseStyle);
    let items = select(&[light, costly, hard, plain], None);
    let block = render(&items).unwrap();
    let at = |id: &str| block.find(&format!("[{id}]")).unwrap_or_else(|| panic!("{id} missing: {block}"));
    assert!(at("c-hard") < at("b-costly") && at("b-costly") < at("a-light") && at("a-light") < at("d-plain"), "{block}");
}

// ------------------------------------------------ the size limit

fn many(n: usize, len: usize) -> Vec<LiveItem> {
    (0..n)
        .map(|i| {
            let mut c = item(&format!("id-{i:03}"), Kind::Rule, vec![Binding::Always], None);
            c.item.text = format!("{i:03} {}", "w".repeat(len));
            c
        })
        .collect()
}

/// THE FIELD CASE: 53 rules, 15.6 KB. Claude Code showed the
/// agent 2 KB of it while THOR counted all 53 as shown.
#[test]
fn a_block_over_the_limit_keeps_whole_rules_only_and_says_how_many_were_left_out() {
    let items = select(&many(53, 280), None);
    let r = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES).unwrap();
    assert!(r.text.len() <= HOOK_OUTPUT_LIMIT_BYTES, "{} bytes", r.text.len());
    assert_eq!(r.shown.len() + r.hidden, 53);
    assert!(r.hidden > 0 && !r.shown.is_empty());
    assert!(r.text.contains(&format!("{} more standing rule(s) did not fit", r.hidden)), "{}", r.text);
    for id in &r.shown {
        assert!(r.text.contains(&format!("[{id}]")), "a shown id must be in the text: {id}");
    }
    let in_text = r.text.lines().filter(|l| l.starts_with("- [")).count();
    assert_eq!(in_text, r.shown.len(), "what is reported shown is exactly what is in the block");
}

/// One rule more than fits: the cut is never silent and never over budget,
/// at every size around the edge.
#[test]
fn one_rule_more_than_fits_is_cut_with_the_note_and_stays_within_the_budget() {
    for len in 150..=330 {
        let items = select(&many(40, len), None);
        let r = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES).unwrap();
        assert!(r.text.len() <= HOOK_OUTPUT_LIMIT_BYTES, "len {len}: {} bytes", r.text.len());
        assert_eq!(r.text.contains("did not fit"), r.hidden > 0, "len {len}: a cut always says so, a full block never does");
        assert_eq!(r.shown.len() + r.hidden, 40);
    }
}

/// The reserve for the note is the note's real size, not a guess: a block
/// that must be cut leaves no more than about one rule of the budget empty.
#[test]
fn the_cut_block_keeps_no_more_spare_room_than_the_note_needs() {
    let items = select(&many(120, 100), None);
    let r = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES).unwrap();
    assert!(r.hidden > 0);
    let spare = HOOK_OUTPUT_LIMIT_BYTES - r.text.len();
    assert!(spare < 110, "{spare} bytes of the budget were left empty");
}

#[test]
fn the_hook_budget_stays_under_the_limit_claude_code_shows_whole() {
    const {
        assert!(HOOK_OUTPUT_LIMIT_BYTES > 9_500);
        assert!(HOOK_OUTPUT_LIMIT_BYTES <= 9_800, "10,000 characters is the line; 9,972 is the largest seen whole");
    }
}

/// The write gate (`model::store`) counts the block's bytes from numbers in
/// `model::item`; they must equal what this module really builds, or a pin
/// would be refused or let through on a wrong count.
#[test]
fn the_write_gates_byte_count_is_the_blocks_real_size() {
    assert_eq!(model::item::FRAMING_LINE_BYTES, crate::render::FRAMING_LINE.len());
    let items = select(&many(7, 123), None);
    let r = render(&items).unwrap();
    let counted = model::item::standing_head_bytes()
        + items.iter().map(|i| model::item::standing_line(&i.id, &i.item.text).len() + 1).sum::<usize>();
    assert_eq!(counted, r.len() + 1, "one newline per line, the last one included");
}

#[test]
fn a_block_that_fits_is_unchanged_and_has_no_note() {
    let items = select(&many(5, 100), None);
    let r = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES).unwrap();
    assert_eq!(r.hidden, 0);
    assert_eq!(r.shown.len(), 5);
    assert_eq!(r.text, render(&items).unwrap());
    assert!(!r.text.contains("did not fit"));
}

#[test]
fn the_heaviest_rules_are_the_ones_that_survive_the_limit() {
    use model::item::Severity;
    let mut all = many(40, 280);
    all[39].item.severity = Some(Severity::Irreversible);
    let items = select(&all, None);
    let r = render_within(&items, 3_000).unwrap();
    assert_eq!(r.shown.first().map(String::as_str), Some("id-039"), "the irreversible rule must come first and fit");
}

#[test]
fn this_projects_own_rules_come_before_global_ones_of_the_same_weight() {
    let global = item("a-global", Kind::Rule, vec![Binding::Always], None);
    let own = item("z-own", Kind::Rule, vec![Binding::Always], Some("thor2"));
    let items = select(&[global, own], Some("thor2"));
    let r = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES).unwrap();
    assert_eq!(r.shown, vec!["z-own".to_string(), "a-global".to_string()]);
}

// ------------------------------------------------ the ranking

fn standing(id: &str, project: Option<&str>, severity: Option<model::item::Severity>) -> LiveItem {
    let mut c = item(id, Kind::Rule, vec![Binding::Always], project);
    c.item.severity = severity;
    c
}

fn order_of(items: &[LiveItem], project: Option<&str>, recent: &[&str]) -> Vec<String> {
    use std::collections::BTreeSet;
    let recent: BTreeSet<String> = recent.iter().map(|s| s.to_string()).collect();
    render_within_ranked(&select(items, project), HOOK_OUTPUT_LIMIT_BYTES, &recent).unwrap().shown
}

/// THE FIELD CASE: about 60 percent of a code task's start
/// block was global style rules and other areas. This project's own facts
/// come first, then heavy rules, then house style, then facts with no project
/// and no weight at all.
#[test]
fn this_projects_facts_come_first_then_heavy_then_house_style_then_the_unweighted_global_ones() {
    use model::item::Severity::{Costly, HouseStyle, Irreversible};
    let items = [
        standing("a-global-none", None, None),
        standing("b-global-house", None, Some(HouseStyle)),
        standing("c-global-costly", None, Some(Costly)),
        standing("d-own-none", Some("alpha"), None),
        standing("e-global-irreversible", None, Some(Irreversible)),
        standing("f-own-costly", Some("alpha"), Some(Costly)),
    ];
    assert_eq!(
        order_of(&items, Some("alpha"), &[]),
        ["f-own-costly", "d-own-none", "e-global-irreversible", "c-global-costly", "b-global-house", "a-global-none"]
    );
}

/// What this project's sessions used lately goes first inside its own place
/// in that order, and never jumps a place.
#[test]
fn a_recent_showing_lifts_a_fact_only_inside_its_own_place() {
    use model::item::Severity::HouseStyle;
    let items = [
        standing("a-own", Some("alpha"), None),
        standing("b-own-used", Some("alpha"), None),
        standing("c-global-house", None, Some(HouseStyle)),
        standing("d-global-none-used", None, None),
    ];
    assert_eq!(
        order_of(&items, Some("alpha"), &["b-own-used", "d-global-none-used"]),
        ["b-own-used", "a-own", "c-global-house", "d-global-none-used"]
    );
}

/// A headless run has the Stop guard and no chat: a fact whose only binding
/// besides Always is the moment of answering or of claiming done is left out
/// of its start block, and the volume record says how many and which.
#[test]
fn a_headless_start_leaves_out_interactive_only_and_answer_only_facts_and_names_them() {
    use intent::Action;
    let plain = item("plain", Kind::Rule, vec![Binding::Always], None);
    let mut chat = item("chat", Kind::Rule, vec![Binding::Always], None);
    chat.item.tags = vec![INTERACTIVE_ONLY_TAG.to_string()];
    let answer = item("answer", Kind::Rule, vec![Binding::Moment(Action::Answer), Binding::Always], None);
    let done = item("done", Kind::Rule, vec![Binding::Always, Binding::Moment(Action::ClaimDone)], None);
    let mixed = item("mixed", Kind::Rule, vec![Binding::Always, Binding::Moment(Action::Answer), Binding::Moment(Action::Push)], None);
    let all = select(&[plain, chat, answer, done, mixed], None);

    let (kept, left_out) = split_for_session_start(all.clone(), true);
    let kept_ids: Vec<&str> = kept.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(kept_ids, ["plain", "mixed"]);
    assert_eq!(left_out.interactive_only, ["chat"]);
    assert_eq!(left_out.answer_only, ["answer", "done"]);

    let (kept, left_out) = split_for_session_start(all, false);
    assert_eq!(kept.len(), 5, "an interactive session is served everything");
    assert!(left_out.interactive_only.is_empty() && left_out.answer_only.is_empty());
}

/// Field test 8: a headless start for a small project was about
/// 70 percent global "always" facts that had nothing to do with the task.
/// A headless start now carries at most `HEADLESS_GLOBAL_CAP` global facts,
/// the irreversible and costly ones first, and every one of this project's.
#[test]
fn a_headless_start_caps_the_global_facts_and_keeps_every_project_fact() {
    use model::item::Severity::{Costly, HouseStyle, Irreversible};
    let mut items = vec![standing("own-1", Some("alpha"), None), standing("own-2", Some("alpha"), Some(HouseStyle))];
    for n in 0..6 {
        items.push(standing(&format!("g-style-{n}"), None, Some(HouseStyle)));
    }
    for n in 0..6 {
        items.push(standing(&format!("g-none-{n}"), None, None));
    }
    items.push(standing("g-costly", None, Some(Costly)));
    items.push(standing("g-irreversible", None, Some(Irreversible)));
    let all = select(&items, Some("alpha"));
    assert_eq!(all.len(), 16);

    let (kept, left_out) = split_for_session_start(all.clone(), true);
    let ids: Vec<&str> = kept.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(kept.len(), 2 + HEADLESS_GLOBAL_CAP);
    assert!(ids.contains(&"own-1") && ids.contains(&"own-2"), "{ids:?}");
    assert!(ids.contains(&"g-irreversible") && ids.contains(&"g-costly"), "heavy ones survive the cap: {ids:?}");
    assert_eq!(left_out.global_capped.len(), 16 - 2 - HEADLESS_GLOBAL_CAP);
    assert!(left_out.global_capped.iter().all(|id| id.starts_with("g-none-") || id.starts_with("g-style-")));

    let (kept, left_out) = split_for_session_start(all, false);
    assert_eq!(kept.len(), 16, "an interactive session is not capped");
    assert!(left_out.global_capped.is_empty());
}

// ------------------------------------------ naming the rules that did not fit

/// The count the "did not fit" line states, or `None` without the line.
fn stated_hidden(text: &str) -> Option<usize> {
    let line = text.lines().find(|l| l.contains("did not fit"))?;
    line.trim_start_matches("[THOR] ").split(' ').next()?.parse().ok()
}

/// A few rules hidden: every id is named, the ones bound to nothing but
/// 'always' first, and the reader is told how to open one.
#[test]
fn a_few_hidden_rules_are_named_with_the_always_only_ones_first() {
    let mut all = many(40, 280);
    // The lightest ids come last in block order; give two of the hidden
    // ones a second binding so they can be told apart.
    for c in all.iter_mut().filter(|c| c.id == "id-037" || c.id == "id-038") {
        c.item.bindings.push(Binding::Target { kind: TargetKind::Command, value: "git".to_string() });
    }
    let items = select(&all, None);
    let r = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES).unwrap();
    assert!(r.hidden > 0 && r.hidden < 10, "fixture: a few hidden, got {}", r.hidden);
    let note = r.text.lines().last().unwrap();
    assert!(note.starts_with(&format!("[THOR] {} more standing rule(s) did not fit", r.hidden)), "{note}");
    for id in &r.hidden_ids {
        assert!(note.contains(id.as_str()), "{id} must be named: {note}");
    }
    assert!(note.contains("get tool"), "{note}");
    assert!(!note.contains("more."), "all are named, so no 'and N more': {note}");
    let first_other = r.hidden_ids.iter().position(|id| id == "id-037" || id == "id-038");
    if let Some(at) = first_other {
        let only_always_before = r.hidden_ids[..at].iter().all(|id| id != "id-037" && id != "id-038");
        assert!(only_always_before, "the always-only ones come first: {:?}", r.hidden_ids);
        assert!(note.find("bound to nothing but 'always'").unwrap() < note.find("Also not shown").unwrap(), "{note}");
    }
}

/// Many hidden: the ids stay inside the allowance, the rest is counted, and
/// the block still fits.
#[test]
fn many_hidden_rules_are_named_up_to_the_allowance_and_the_rest_counted() {
    let items = select(&many(150, 100), None);
    let r = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES).unwrap();
    assert!(r.hidden > 60, "fixture: many hidden, got {}", r.hidden);
    assert!(r.text.len() <= HOOK_OUTPUT_LIMIT_BYTES, "{} bytes", r.text.len());
    let note = r.text.lines().last().unwrap();
    let named = r.hidden_ids.iter().filter(|id| note.contains(id.as_str())).count();
    assert!(named < r.hidden, "not all fit in the allowance");
    assert!(named * "id-000".len() + named.saturating_sub(1) * 2 <= HIDDEN_IDS_ALLOWANCE, "{named} ids named");
    assert!(note.contains(&format!(" And {} more.", r.hidden - named)), "{note}");
    assert_eq!(stated_hidden(&r.text), Some(r.hidden));
    assert_eq!(r.shown.len() + r.hidden, 150);
}

/// A store where everything fits prints no such line.
#[test]
fn nothing_hidden_means_no_line_and_no_ids() {
    let items = select(&many(10, 100), None);
    let r = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES).unwrap();
    assert_eq!((r.hidden, r.hidden_ids.len()), (0, 0));
    assert!(!r.text.contains("did not fit"));
}

/// The limit holds for every number of rules from 0 to 200, at several
/// rule sizes, and the count the line states is the count really hidden.
#[test]
fn the_byte_limit_holds_for_every_number_of_rules_from_0_to_200() {
    for len in [20, 100, 280] {
        for n in 0..=200 {
            let items = select(&many(n, len), None);
            let Some(r) = render_within(&items, HOOK_OUTPUT_LIMIT_BYTES) else {
                assert_eq!(n, 0);
                continue;
            };
            assert!(r.text.len() <= HOOK_OUTPUT_LIMIT_BYTES, "n {n} len {len}: {} bytes", r.text.len());
            assert_eq!(r.shown.len() + r.hidden, n, "n {n} len {len}");
            assert_eq!(r.hidden_ids.len(), r.hidden);
            assert_eq!(stated_hidden(&r.text), (r.hidden > 0).then_some(r.hidden), "n {n} len {len}");
            let in_text = r.text.lines().filter(|l| l.starts_with("- [")).count();
            assert_eq!(in_text, r.shown.len(), "n {n} len {len}: shown is what is in the block");
        }
    }
}
