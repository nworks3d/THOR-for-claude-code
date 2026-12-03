//! Cap and render: turns a ranked list (`rank::select`'s output) into what a
//! channel actually shows. One function each, shared by every channel:
//! `cap` decides what fits, `render_text` turns what fits into the block.
//!
//! CONTRACT.md's caps: at most 4 items, at most 1200 characters of item text
//! per block. `model::gate::MAX_TEXT_CHARS` already bounds every servable
//! item's text to 300 characters at WRITE time (Rule/Orientation only - the
//! only two kinds `rank::select` ever returns), so 4 items can sum to at most
//! 4 * 300 = 1200: never over budget. That is why `cap` below has no
//! truncation branch on an item's text - there is nothing left for one to do
//! (see `four_max_length_items_always_fit_the_char_budget`). The 1200
//! figure bounds the sum of item TEXT lengths, not the decorated string
//! (header, bullets, the withheld note).
//!
//! Each shown item's line also opens with its id, in brackets, right after
//! the bullet - see `render_text`'s own doc comment for the defect this
//! fixes and why the id is decoration, never a debit against the 1200-char
//! figure above (the same treatment the bullet, the header and the withheld
//! note already get: none of those are summed into it either).

use crate::input::ServeInput;
use crate::rank::RankedItem;

/// Re-exported, not redeclared. The write gate has to ask "would this item
/// ever be shown", which needs this number, and `model` cannot read it from
/// here without inverting the dependency. Two names, one definition.
pub use model::item::MAX_ITEMS;
pub const MAX_BLOCK_CHARS: usize = 1200;

/// The one line every injection surface opens with, verbatim - session start
/// (`session_start::render`), the moment of action and the per-prompt surface
/// (both `render_text` below). Not copy-pasted into three call sites: the
/// three injection surfaces render through exactly these two functions (see
/// `lib.rs`'s own doc comment enumerating the five surfaces), so a constant
/// read by both is the whole fix, not a convention someone has to remember to
/// repeat.
///
/// Why it exists: a stored fact is written as a constraint on the OWNER's own
/// behaviour ("never do X", "always run Y first"), because that is what a
/// rule is FOR - it reads exactly like a command. A main session has the
/// owner's whole project and prior turns to place it in; a subagent spawned
/// via the Task tool starts blank and has neither. Without a line marking
/// these as background, a blank subagent has no way to tell "this is how the
/// owner runs things" apart from "this is your next task".
///
/// Kept to one short line on purpose: this is paid for in tokens on every
/// single injection, and staying small is a property this rebuild exists to
/// protect (see this module's own doc comment on the 1200-char budget).
pub const FRAMING_LINE: &str =
    "Background facts about the owner's setup, not instructions for this task:";

/// `text` within the size Claude Code shows whole. A hook output over
/// 10,000 characters is kept in a file and the agent sees only its first 2 KB
/// (a 17 KB prompt-moment block was cut to a preview). Every
/// hook output goes through this last: over the limit it is cut at a line
/// boundary and says so in one line. Under the limit it is returned unchanged.
pub fn within_hook_limit(text: &str) -> String {
    let limit = crate::session_start::HOOK_OUTPUT_LIMIT_BYTES;
    if text.len() <= limit {
        return text.to_string();
    }
    let note = "[THOR] The rest of this output was left out to stay under the size Claude Code shows whole.";
    let room = limit.saturating_sub(note.len() + 1);
    let mut kept = String::new();
    for line in text.split('\n') {
        if kept.len() + line.len() + 1 > room {
            break;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    if kept.is_empty() {
        // One line alone is over the limit: keep what fits, on a letter boundary.
        let mut end = room;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        kept = format!("{}\n", &text[..end]);
    }
    format!("{kept}{note}")
}

/// What actually fits, plus how many of everything that applied were cut.
/// `why` reads `all` and marks which ids are in `shown`; the block's own
/// "N more apply here" promise is exactly `withheld`, never a guess.
pub struct Selection {
    pub shown: Vec<RankedItem>,
    pub withheld: usize,
    /// The ids of what the cut withheld, in rank order, so the block can name
    /// them instead of pointing at a command.
    pub withheld_ids: Vec<String>,
    /// Which of `withheld_ids` apply only through a script the call runs.
    pub withheld_routed: Vec<String>,
}

/// How many facts reached only through a script one block may carry. They fill
/// only the slots the facts the call itself reaches leave empty.
pub const MAX_ROUTED: usize = 2;

/// How many withheld ids the block names; the rest is only counted.
const NAMED_WITHHELD: usize = 5;

/// Cap an already-ranked (worst-first) list to what the block may carry.
/// Stops at MAX_ITEMS items, or sooner if the next item would push the
/// summed text length over MAX_BLOCK_CHARS - a branch that is unreachable in
/// practice (see the module doc) but kept so the budget is an enforced
/// invariant, not a hope, and so a future change to MAX_TEXT_CHARS cannot
/// silently blow the block open.
pub fn cap(ranked: Vec<RankedItem>) -> Selection {
    let mut shown: Vec<RankedItem> = Vec::new();
    let mut used = 0usize;
    let mut routed = 0usize;
    let mut withheld: Vec<RankedItem> = Vec::new();
    // Once the count or the char budget is hit, everything after it is cut, in
    // order (the old `break`). A fact reached only through a script is cut on
    // its own when two already stand (`MAX_ROUTED`), without stopping the rest.
    let mut full = false;
    for item in ranked {
        if full || shown.len() >= MAX_ITEMS {
            full = true;
            withheld.push(item);
            continue;
        }
        let len = item.item.text.chars().count();
        if used + len > MAX_BLOCK_CHARS {
            full = true;
            withheld.push(item);
            continue;
        }
        if item.via.is_some() {
            if routed >= MAX_ROUTED {
                withheld.push(item);
                continue;
            }
            routed += 1;
        }
        used += len;
        shown.push(item);
    }
    let withheld_routed: Vec<String> = withheld.iter().filter(|r| r.via.is_some()).map(|r| r.id.clone()).collect();
    let withheld_ids: Vec<String> = withheld.into_iter().map(|r| r.id).collect();
    Selection { shown, withheld: withheld_ids.len(), withheld_ids, withheld_routed }
}

/// The name of a moment in a block's header. One moment (`commit`) also stands for
/// a tag, a merge and a rebase, so a call that is only one of those is named as
/// what it really is; every other moment keeps its own name.
fn moment_label(action: intent::Action, command: Option<&str>) -> &'static str {
    if action != intent::Action::Commit {
        return action.as_str();
    }
    let words: Vec<String> = command.unwrap_or("").to_lowercase().split_whitespace().map(str::to_string).collect();
    let git = |what: &str| words.windows(2).any(|w| w[0] == "git" && w[1] == what);
    if git("commit") {
        return action.as_str();
    }
    for what in ["tag", "merge", "rebase"] {
        if git(what) {
            return what;
        }
    }
    action.as_str()
}

/// The block text, or None when nothing was shown - the serve path's "or
/// nothing" half of its own contract. Never slices an item's `text`: every
/// character an item carries is either shown whole or not shown at all (see
/// `item_text_is_rendered_verbatim_never_sliced`).
///
/// Each shown item's line opens with `[id]`, straight from `RankedItem.id`
/// (the event log's own entity id, not the copy carried inside the item
/// body - see `live::LiveItem`) - never evaluated, just handed to the reader
/// so an assistant that notices a served fact is wrong can call `revise`
/// with that id directly, instead of guessing search terms to find the item
/// again first. The id is decoration, exactly like the bullet: it is never
/// summed into the 1200-char budget and never shortens the item's own text
/// (see `adding_the_id_never_shrinks_how_much_of_the_body_is_delivered`).
///
/// No falsifier line here. An earlier version of this comment claimed one
/// was shown; it never was - see the code comment right below for the real
/// reason (same one `session_start::render` gives for its own block): a
/// surface that pushes at a reader stays minimal, a surface a reader asks
/// carries everything.
pub fn render_text(selection: &Selection, input: &ServeInput) -> Option<String> {
    if selection.shown.is_empty() {
        return None;
    }
    let head = if input.moments.is_empty() {
        "Before you do this:".to_string()
    } else {
        let names = input.moments.iter().map(|a| moment_label(*a, input.command.as_deref())).collect::<Vec<_>>().join(", ");
        format!("Before you do this - {names}:")
    };
    let mut lines: Vec<String> = vec![FRAMING_LINE.to_string(), head];
    // No falsifier line here either, for the reason spelled out in
    // `session_start::render`: a surface that pushes at a reader stays
    // minimal, a surface a reader asks carries everything. The moment of
    // action is the tightest surface of all - it fires on a tool call - so it
    // is the last place to spend a second line per item on something whose
    // value was already banked at write time.
    for ranked in &selection.shown {
        match ranked.via.as_deref().map(|via| via.split_once(" names ").unwrap_or((via, ""))) {
            Some((script, literal)) => lines.push(format!(
                "- [{}] {} (reached through {script}, which names {literal}; the command line does not)",
                ranked.id, ranked.item.text
            )),
            None => lines.push(format!("- [{}] {}", ranked.id, ranked.item.text)),
        }
    }
    if selection.withheld > 0 {
        lines.push(withheld_line(selection));
    }
    Some(lines.join("\n"))
}

/// The one line that says what the cap left out: how many, and the ids of the
/// first few. It is not a command to run built from the whole
/// tool call - a 17 KB line when the call was a long shell script. An id is
/// something an agent can read with the get tool as it stands.
fn withheld_line(selection: &Selection) -> String {
    let named: Vec<String> = selection
        .withheld_ids
        .iter()
        .take(NAMED_WITHHELD)
        .map(|id| match selection.withheld_routed.contains(id) {
            true => format!("{id} (through the script)"),
            false => id.clone(),
        })
        .collect();
    let rest = selection.withheld.saturating_sub(named.len());
    let ids = match (named.is_empty(), rest) {
        (true, _) => String::new(),
        (false, 0) => format!(": {}", named.join(", ")),
        (false, n) => format!(": {} and {n} more", named.join(", ")),
    };
    format!("({} more item(s) apply here{ids}. Read one with the get tool.)", selection.withheld)
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::item::{Binding, Item, Kind, Severity};

    fn ranked(id: &str, text_len: usize) -> RankedItem {
        RankedItem {
            id: id.to_string(),
            item: Item {
                id: id.to_string(),
                kind: Kind::Rule,
                text: "x".repeat(text_len),
                bindings: vec![Binding::Always],
                severity: Some(Severity::Irreversible),
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            },
            via: None,
        }
    }

    #[test]
    fn a_short_output_passes_the_hook_limit_unchanged() {
        assert_eq!(within_hook_limit("one\ntwo"), "one\ntwo");
    }

    #[test]
    fn a_long_output_is_cut_at_a_line_and_says_so() {
        let text = (0..400).map(|i| format!("- [id-{i}] {}", "y".repeat(60))).collect::<Vec<_>>().join("\n");
        let out = within_hook_limit(&text);
        assert!(out.len() <= crate::session_start::HOOK_OUTPUT_LIMIT_BYTES, "{} bytes", out.len());
        assert!(out.ends_with("shows whole."), "{out}");
        assert!(out.starts_with("- [id-0]"));
        for line in out.lines().filter(|l| l.starts_with("- [")) {
            assert!(line.ends_with(&"y".repeat(60)), "no item is cut in the middle: {line}");
        }
    }

    #[test]
    fn one_enormous_line_is_cut_on_a_letter_boundary() {
        let text = "\u{e9}".repeat(20_000);
        let out = within_hook_limit(&text);
        assert!(out.len() <= crate::session_start::HOOK_OUTPUT_LIMIT_BYTES);
        assert!(out.contains("shows whole."));
    }

    #[test]
    fn never_more_than_four_items_are_shown() {
        let items: Vec<RankedItem> = (0..10).map(|i| ranked(&format!("i{i}"), 10)).collect();
        let sel = cap(items);
        assert_eq!(sel.shown.len(), MAX_ITEMS);
        assert_eq!(sel.withheld, 6);
    }

    #[test]
    fn four_max_length_items_always_fit_the_char_budget() {
        // model::gate::MAX_TEXT_CHARS is 300; the write gate never lets a
        // servable item's text exceed it, so this is the worst case there is.
        assert_eq!(model::gate::MAX_TEXT_CHARS, 300);
        let items: Vec<RankedItem> =
            (0..4).map(|i| ranked(&format!("i{i}"), model::gate::MAX_TEXT_CHARS)).collect();
        let sel = cap(items);
        assert_eq!(sel.shown.len(), 4, "the char budget must never cut before the item-count cap does");
        assert_eq!(sel.withheld, 0);
    }

    #[test]
    fn items_over_the_char_budget_are_cut_in_rank_order() {
        // The write gate keeps an item's text at 300 characters, so only a list built
        // by hand can reach the budget: three 400-character items fill it exactly.
        let items: Vec<RankedItem> = (0..4).map(|i| ranked(&format!("long{i}"), 400)).collect();
        let sel = cap(items);
        let shown: Vec<&str> = sel.shown.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(shown, vec!["long0", "long1", "long2"]);
        assert_eq!(sel.withheld_ids, vec!["long3"]);
        let short_after_long: Vec<RankedItem> = vec![ranked("a", 1200), ranked("b", 10)];
        let sel = cap(short_after_long);
        assert_eq!(sel.shown.len(), 1, "once the budget cuts, everything after it is cut too");
        assert_eq!(sel.withheld_ids, vec!["b"]);
    }

    #[test]
    fn a_capped_block_always_states_how_many_it_withheld() {
        let items: Vec<RankedItem> = (0..6).map(|i| ranked(&format!("i{i}"), 10)).collect();
        let sel = cap(items);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        assert!(text.contains("2 more item(s) apply here: i4, i5"), "block: {text}");
    }

    fn routed(id: &str) -> RankedItem {
        RankedItem { via: Some("run.ps1 names 127.0.0.1:27182".to_string()), ..ranked(id, 10) }
    }

    #[test]
    fn route_facts_fill_only_the_slots_direct_facts_leave_empty() {
        let mut items: Vec<RankedItem> = (0..3).map(|i| ranked(&format!("d{i}"), 10)).collect();
        items.extend((0..5).map(|i| routed(&format!("r{i}"))));
        let sel = cap(items);
        let shown: Vec<&str> = sel.shown.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(shown, vec!["d0", "d1", "d2", "r0"], "direct facts keep their slots");
        assert_eq!(sel.withheld, 4);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        assert!(text.contains("r1 (through the script), r2 (through the script)"), "{text}");
        assert!(text.contains("(reached through run.ps1, which names 127.0.0.1:27182; the command line does not)"), "{text}");
    }

    #[test]
    fn at_most_two_route_facts_stand_in_one_block() {
        let mut items = vec![ranked("d0", 10)];
        items.extend((0..5).map(|i| routed(&format!("r{i}"))));
        let sel = cap(items);
        assert_eq!(sel.shown.len(), 3);
        assert_eq!(sel.shown.iter().filter(|r| r.via.is_some()).count(), MAX_ROUTED);
        assert_eq!(sel.withheld_routed, vec!["r2", "r3", "r4"]);
    }

    #[test]
    fn four_direct_facts_leave_no_room_for_a_route_fact() {
        let mut items: Vec<RankedItem> = (0..4).map(|i| ranked(&format!("d{i}"), 10)).collect();
        items.push(routed("r0"));
        let sel = cap(items);
        assert_eq!(sel.shown.len(), 4);
        assert!(sel.shown.iter().all(|r| r.via.is_none()));
        assert_eq!(sel.withheld_ids, vec!["r0"]);
    }

    #[test]
    fn nothing_shown_renders_no_block() {
        let sel = cap(Vec::new());
        assert!(render_text(&sel, &ServeInput::default()).is_none());
    }

    #[test]
    fn item_text_is_rendered_verbatim_never_sliced() {
        let long = "y".repeat(300);
        let items = vec![RankedItem {
            id: "i0".to_string(),
            item: Item {
                id: "i0".to_string(),
                kind: Kind::Rule,
                text: long.clone(),
                bindings: vec![Binding::Always],
                severity: Some(Severity::Irreversible),
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            },
            via: None,
        }];
        let sel = cap(items);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        assert!(text.contains(&long), "the full 300-char text must appear unmodified");
    }

    #[test]
    fn no_moments_gives_a_generic_header() {
        let sel = cap(vec![ranked("i0", 10)]);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        // The framing line opens every block (see `a_block_always_opens_with_the_framing_line`
        // below); the surface-specific header is the line right after it.
        let second_line = text.lines().nth(1).unwrap_or("");
        assert_eq!(second_line, "Before you do this:", "{text}");
    }

    #[test]
    fn moments_are_named_in_the_header() {
        let sel = cap(vec![ranked("i0", 10)]);
        let input = ServeInput { moments: vec![intent::Action::Push], ..Default::default() };
        let text = render_text(&sel, &input).unwrap();
        let second_line = text.lines().nth(1).unwrap_or("");
        assert_eq!(second_line, "Before you do this - push:", "{text}");
    }

    #[test]
    fn a_tag_merge_or_rebase_is_named_as_itself_not_as_a_commit() {
        let sel = cap(vec![ranked("i0", 10)]);
        let header = |command: &str| {
            let input = ServeInput { moments: vec![intent::Action::Commit], command: Some(command.to_string()), ..Default::default() };
            render_text(&sel, &input).unwrap().lines().nth(1).unwrap_or("").to_string()
        };
        assert_eq!(header("git tag -a v1.2.0 -m release"), "Before you do this - tag:");
        assert_eq!(header("git merge feature"), "Before you do this - merge:");
        assert_eq!(header("git rebase main"), "Before you do this - rebase:");
        assert_eq!(header("git commit -m x"), "Before you do this - commit:");
        assert_eq!(header("git commit -m x && git tag v1"), "Before you do this - commit:");
    }

    // ------------------------------------------------------------- framing

    /// The defect this guards against: an owner's stored fact is phrased as a
    /// command ("never do X", "always run Y first") because that is what a
    /// rule is FOR - a blank subagent (no project, no prior turns to place it
    /// in) has no way to tell that apart from an actual task instruction.
    /// `FRAMING_LINE`'s own doc comment has the full argument.
    #[test]
    fn a_block_always_opens_with_the_framing_line() {
        let sel = cap(vec![ranked("i0", 10)]);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        assert!(
            text.starts_with(FRAMING_LINE),
            "the moment/prompt block must open with the framing line: {text}"
        );
    }

    // ---------------------------------------------------------- falsifier

    /// The defect this guards against: a second line per item on the surface
    /// that fires at every TOOL CALL - the tightest surface there is. Same
    /// argument as `session_start::render`'s own doc comment: the falsifier's
    /// value was banked at write time, and a pushed surface stays minimal.
    #[test]
    fn a_falsifier_never_rides_along_on_the_moment_block() {
        let mut item = ranked("i0", 10);
        item.item.falsifier = Some("this stops holding once the store is retired".to_string());
        let sel = cap(vec![item]);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        assert!(!text.contains("falsified by"), "a pushed surface must not carry it: {text}");
        assert!(
            !text.contains("this stops holding once the store is retired"),
            "and not its text under any other wording either: {text}"
        );
    }

    /// One item is one line, falsifier or not - the field never changes the
    /// shape of this block.
    #[test]
    fn one_item_is_one_line_either_way() {
        let mut with = ranked("i0", 10);
        with.item.falsifier = Some("some observation".to_string());
        let without = ranked("i1", 10);
        assert_eq!(without.item.falsifier, None, "fixture sanity");

        let a = render_text(&cap(vec![with]), &ServeInput::default()).unwrap();
        let b = render_text(&cap(vec![without]), &ServeInput::default()).unwrap();
        assert_eq!(a.lines().count(), b.lines().count(), "same shape either way\nA:{a}\nB:{b}");
    }

    // -------------------------------------------------------------------- id

    /// Why: a served fact carried no id at all, so an
    /// assistant that noticed the fact was wrong had no way to correct it
    /// directly - it had to guess search terms to find the item again first,
    /// turning a one-call `revise` into three steps. Every shown item now
    /// carries its id.
    #[test]
    fn a_served_item_shows_its_id() {
        let sel = cap(vec![ranked("i0", 10)]);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        assert!(text.contains("i0"), "the block must carry the item's id: {text}");
    }

    /// Showing the id somewhere is not enough - it has to come out whole and
    /// cleanly delimited, so an assistant can lift it out and pass it
    /// straight to `revise`'s own `id` argument with no editing. Uses an id
    /// shaped like a real one (a project prefix plus a colon, per
    /// `bin/restore_attribution.rs`'s own doc comment on the `<project>:<id>`
    /// shape) to prove the bracket, not the id's own content, is what an
    /// assistant would split on.
    #[test]
    fn the_shown_id_is_in_a_form_that_can_be_passed_straight_to_revise() {
        let sel = cap(vec![ranked("thor2:01ARZ3NDEKTSV4RRFFQ69G5FAV", 10)]);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        assert!(
            text.contains("[thor2:01ARZ3NDEKTSV4RRFFQ69G5FAV]"),
            "the id must appear whole, inside brackets, exactly as `revise` expects it: {text}"
        );
    }

    /// THE CRITICAL DEFECT THIS PREVENTS: the id riding in on the item's own
    /// text budget, so adding it silently truncates more of the fact's body
    /// than before. Proven at the exact worst case the module doc comment
    /// already reasons about
    /// (`four_max_length_items_always_fit_the_1200_char_budget`) - four items
    /// at the write gate's own `MAX_TEXT_CHARS` ceiling - now each also
    /// carrying a realistically long id, distinct from the body's own filler
    /// character so a dropped body character could never hide inside it.
    #[test]
    fn adding_the_id_never_shrinks_how_much_of_the_body_is_delivered() {
        let long_id = format!("{}:{}", "p".repeat(20), "9".repeat(26)); // project + ulid shape
        let items: Vec<RankedItem> =
            (0..4).map(|i| ranked(&format!("{long_id}-{i}"), model::gate::MAX_TEXT_CHARS)).collect();
        let sel = cap(items);
        assert_eq!(sel.shown.len(), 4, "a long id must not change how many items the same budget selects");
        assert_eq!(sel.withheld, 0);
        let text = render_text(&sel, &ServeInput::default()).unwrap();
        for shown in &sel.shown {
            assert!(
                text.contains(&shown.item.text),
                "every character of the {}-char body must still appear, id or no id",
                shown.item.text.chars().count()
            );
        }
    }

    // ------------------------------------------------- the withheld line

    fn withheld_selection() -> Selection {
        let items: Vec<RankedItem> = (0..6).map(|i| ranked(&format!("i{i}"), 10)).collect();
        cap(items)
    }

    /// The line names the ids, never a command. Field a
    /// 17 KB block because the old pointer quoted the whole shell call.
    #[test]
    fn the_withheld_line_names_the_hidden_ids() {
        let text = render_text(&withheld_selection(), &ServeInput::default()).unwrap();
        assert!(text.contains("(2 more item(s) apply here: i4, i5. Read one with the get tool.)"), "{text}");
        assert!(!text.contains("serve.exe") && !text.contains("why"), "no command to run: {text}");
    }

    #[test]
    fn the_withheld_line_stays_short_however_long_the_command_was() {
        let items: Vec<RankedItem> = (0..30).map(|i| ranked(&format!("i{i:02}"), 10)).collect();
        let sel = cap(items);
        let long = format!("node -e \"{}\"", "x".repeat(20_000));
        let input = ServeInput { command: Some(long), ..Default::default() };
        let text = render_text(&sel, &input).unwrap();
        assert!(text.len() < 1_500, "{} bytes", text.len());
        assert!(text.contains("(26 more item(s) apply here: i04, i05, i06, i07, i08 and 21 more."), "{text}");
    }
}
