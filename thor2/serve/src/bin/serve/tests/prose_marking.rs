use super::*;
use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};

fn ranked_command_item(id: &str, check: Option<Check>) -> RankedItem {
    RankedItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("{id}: never carry the forbidden text"),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
            severity: Some(Severity::HouseStyle),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some(format!("{id} turns out fine anyway")),
            check,
        },
        via: None,
    }
}

// ------------------------------------------------- check's own marking

/// Why: `render_text` is the one shared renderer
/// for `check`, `hook` and `prompt` alike (see `mark_prohibitions`'s own
/// doc comment) - marking INSIDE it would leak straight into the hook's
/// own `additionalContext`, which must never change. `mark_prohibitions`
/// must therefore only ever ADD a line, never touch one that was already
/// there: every line `render_text` produced must still be found, whole,
/// in the marked output, plus the new marker.
#[test]
fn marking_a_prohibited_item_keeps_every_original_line_and_adds_the_marker() {
    let shown = vec![
        ranked_command_item("p1", Some(Check::Forbidden { literals: vec!["--force".to_string()] })),
        ranked_command_item("a1", None),
    ];
    let selection = render::Selection { shown: shown.clone(), withheld: 0, withheld_ids: Vec::new(), withheld_routed: Vec::new() };
    let input = ServeInput { command: Some("git push --force origin main".to_string()), ..Default::default() };
    let before = render::render_text(&selection, &input)
        .expect("fixture must render a block");

    let after = mark_prohibitions(&before, &shown, &shown, "git push --force origin main", None);

    for line in before.lines() {
        assert!(after.contains(line), "an original line went missing: {line:?}\nafter:\n{after}");
    }
    assert!(after.contains("[PROHIBITS]"), "the prohibited item must be marked: {after}");
    assert!(after.contains("--force"), "the marker must name the matched literal: {after}");
    assert!(
        !after.lines().any(|l| l.contains("a1") && l.contains("PROHIBITS")),
        "the advice item must never be marked: {after}"
    );
}

/// An item whose check never matches this command stays unmarked -
/// `mark_prohibitions` must add nothing at all when nothing classifies
/// as a prohibition.
#[test]
fn a_block_with_no_prohibition_is_returned_unchanged() {
    let shown = vec![ranked_command_item("a1", None)];
    let selection = render::Selection { shown: shown.clone(), withheld: 0, withheld_ids: Vec::new(), withheld_routed: Vec::new() };
    let input = ServeInput { command: Some("git status".to_string()), ..Default::default() };
    let before = render::render_text(&selection, &input).unwrap();

    let after = mark_prohibitions(&before, &shown, &shown, "git status", None);
    assert_eq!(before, after, "nothing to mark means nothing added");
}

/// THE EXACT DEFECT THIS CLOSES: a rule that really would refuse the
/// command being asked about, but lost its place in the shown block to
/// heavier items, must not be invisible to `check`'s own prose - a
/// reader of that prose was told nothing was wrong. Four
/// heavier, unrelated items fill `MAX_ITEMS`; a fifth, lighter one
/// carries a real `Forbidden` check matching the command but never makes
/// the block. The existing block (the four heavier items' own bullets)
/// must stay byte-for-byte what it always was; the fifth is named
/// UNDERNEATH it, never inside it.
#[test]
fn a_prohibition_outranked_at_its_own_anchor_is_named_underneath_the_block_instead_of_staying_invisible() {
    let heavier: Vec<RankedItem> = (0..model::item::MAX_ITEMS)
        .map(|i| ranked_command_item(&format!("heavy{i}"), None))
        .collect();
    let outranked = ranked_command_item(
        "skip-hooks-rule",
        Some(Check::Forbidden { literals: vec!["--no-verify".to_string()] }),
    );
    let mut all = heavier.clone();
    all.push(outranked.clone());
    let selection = render::Selection { shown: heavier.clone(), withheld: 1, withheld_ids: vec!["held-back".to_string()], withheld_routed: Vec::new() };
    // A command the fixtures' own anchor ("git push") reaches - see
    // `rows_stay_paired_with_the_right_item_across_several_at_once`.
    let command = "git push --no-verify origin main";
    let input = ServeInput { command: Some(command.to_string()), ..Default::default() };
    let before = render::render_text(&selection, &input)
        .expect("fixture must render a block");
    assert!(
        !before.contains("skip-hooks-rule"),
        "sanity: the outranked rule must not already be in the shown block: {before}"
    );

    let after = mark_prohibitions(&before, &all, &heavier, command, None);

    for line in before.lines() {
        assert!(after.contains(line), "an original line went missing: {line:?}\nafter:\n{after}");
    }
    assert!(
        after.contains("NOT SHOWN") && after.contains("skip-hooks-rule"),
        "the outranked prohibition must be named, marked as not shown: {after}"
    );
    assert!(after.contains("--no-verify"), "the marker must name the matched literal: {after}");
    assert!(
        after.contains("heavier items hold the block"),
        "the marker must say WHY it is missing from the block above: {after}"
    );
}

// --------------------------------------------------- why's own marking

/// The identical guarantee as `check`'s own marker, proven at the
/// `why_lines` level instead: every original two-line description stays
/// exactly as it read, and the marker is a THIRD, separate line, never a
/// rewrite of either.
#[test]
fn why_lines_keep_the_original_two_lines_and_add_a_third_for_a_prohibition() {
    let items = vec![ranked_command_item("p1", Some(Check::Forbidden { literals: vec!["--force".to_string()] }))];
    let shown_ids: std::collections::HashSet<&str> = ["p1"].into_iter().collect();

    let lines = why_lines(&items, &shown_ids, "git push --force origin main");
    assert_eq!(lines.len(), 3, "two original lines plus one marker: {lines:?}");
    // "shown" (the fixture's own `shown_ids`) prints as a one-char mark
    // (a plain space) THEN the format string's own literal space before
    // "[" - two spaces total before the bracket, not one.
    assert_eq!(lines[0], "  [HouseStyle] p1: never carry the forbidden text");
    assert_eq!(lines[1], "    id p1   kind Rule");
    assert!(lines[2].contains("[PROHIBITS]") && lines[2].contains("--force"), "{}", lines[2]);
}

/// An item that is not a prohibition for this command produces exactly
/// its two original lines, no third one.
#[test]
fn why_lines_add_nothing_for_advice() {
    let items = vec![ranked_command_item("a1", None)];
    let shown_ids: std::collections::HashSet<&str> = ["a1"].into_iter().collect();

    let lines = why_lines(&items, &shown_ids, "git push --force origin main");
    assert_eq!(lines.len(), 2, "{lines:?}");
}
