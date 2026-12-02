use super::*;

/// The block text, or `None` when nothing applies - never a truncated list:
/// every item `select` returns is rendered whole, with no `render::cap` in
/// this surface's path at all.
///
/// Each shown item's line opens with `[id]`, straight from `RankedItem.id`
/// (the event log's own entity id, not the copy carried inside the item
/// body - see `live::LiveItem`) - the same bracket form and the same field
/// `render::render_text` uses for the moment/prompt surfaces. See that
/// function's own doc comment for the defect this closes: a served fact
/// with no id forces an assistant that notices it is wrong to guess search
/// terms to find the item again before it can call `revise`. There is no
/// budget to protect the id from here, unlike that surface: this one never
/// truncates anything to begin with (see the paragraph above), so the id is
/// always additive, never a trade against how much of the body is delivered
/// (see `adding_the_id_never_shrinks_how_much_of_the_body_is_delivered`).
///
/// The `falsifier` is deliberately NOT printed here, and this is the one
/// place worth arguing about, so the argument is written down.
///
/// Its value is at WRITE time: it forces the author to name the observation
/// that would make the fact false, and refusing a rule without one is what
/// keeps the store honest. That value is already banked by the time anything
/// reaches this surface. Printing it back on every session start roughly
/// DOUBLED this block on the real store (1900 to 3700 characters) for a
/// benefit nothing has measured - and this whole rebuild exists because the
/// blocks were too noisy, so paying that with no evidence is the exact trade
/// 2.0 is against.
///
/// The line 2.0 draws instead: surfaces that PUSH at a reader stay minimal;
/// surfaces a reader ASKS carry everything. So the falsifier travels on `get`
/// (one item, on request, whole) and is counted in `status`/`doctor`, and
/// never rides along on session start, the moment of action, or the prompt.
pub fn render(items: &[RankedItem]) -> Option<String> {
    render_within(items, usize::MAX).map(|r| r.text)
}

/// The most bytes a hook output may carry. Claude Code keeps a hook output
/// longer than 10,000 characters in a file and shows the agent only its first
/// 2 KB
/// arrived whole was 9,972 characters, the smallest that was cut was 9.8 KB,
/// i.e. 10,035 bytes). The budget counts BYTES, never fewer than characters, so
/// a multi-byte letter only makes it safer. 9,800 keeps 200 bytes under the
/// 10,000-character line and 172 under the largest output seen whole; it was
/// 9,500, which left about one pinned rule of slack on a full block.
///
/// The number lives in `model::item`, because the write gate refuses a pin that
/// would not fit in it; this is the same constant.
pub const HOOK_OUTPUT_LIMIT_BYTES: usize = model::item::HOOK_OUTPUT_LIMIT_BYTES;

/// The most bytes of rule ids the "did not fit" line names. The rest is
/// counted ("and N more"). Nothing may be crowded out silently, and the line
/// comes out of the same budget as the rules.
pub const HIDDEN_IDS_ALLOWANCE: usize = 400;

/// A rule that did not fit: its id, and whether `Always` is its only binding.
/// Such a rule is reachable nowhere else (no command, file or moment brings it
/// back), so the line names those first.
pub(crate) struct Hidden<'a> {
    id: &'a str,
    only_always: bool,
}

/// The one line that says which standing rules were left out: the ones bound
/// to nothing but `Always` first, then the others, at most
/// `HIDDEN_IDS_ALLOWANCE` bytes of ids, then "and N more". Printed whenever
/// anything is cut, never otherwise.
pub(crate) fn not_fit_note(hidden: &[Hidden]) -> String {
    let mut named_only_always: Vec<&str> = Vec::new();
    let mut named_others: Vec<&str> = Vec::new();
    let mut used = 0;
    let in_order = hidden.iter().filter(|h| h.only_always).chain(hidden.iter().filter(|h| !h.only_always));
    for h in in_order {
        let cost = h.id.len() + if used == 0 { 0 } else { 2 };
        if used + cost > HIDDEN_IDS_ALLOWANCE {
            break;
        }
        used += cost;
        match h.only_always {
            true => named_only_always.push(h.id),
            false => named_others.push(h.id),
        }
    }
    let rest = hidden.len() - named_only_always.len() - named_others.len();
    let mut note = format!("[THOR] {} more standing rule(s) did not fit in this block and are not shown.", hidden.len());
    if !named_only_always.is_empty() {
        note.push_str(&format!(
            " These are bound to nothing but 'always', so nothing else brings them back: {}.",
            named_only_always.join(", ")
        ));
    }
    if !named_others.is_empty() {
        note.push_str(&format!(" Also not shown: {}.", named_others.join(", ")));
    }
    if rest > 0 {
        note.push_str(&format!(" And {rest} more."));
    }
    note.push_str(
        " Open one with the get tool (give it the id), or use the lookup tool when something you are about to do may be covered.",
    );
    note
}

/// What `render_within` put in the block.
pub struct Rendered {
    pub text: String,
    /// The ids that are really in `text`, in order. Only these were shown.
    pub shown: Vec<String>,
    /// How many standing rules did not fit and are not in `text`.
    pub hidden: usize,
    /// The ids of those rules: the ones bound to nothing but `Always` first,
    /// then the others, each in block order.
    pub hidden_ids: Vec<String>,
}

/// The standing-rules block, kept within `budget` bytes. Nothing is cut in the
/// middle: every rule is in the block whole or not in it at all. This project's
/// own facts come first, then the heavy global rules, then house style, then the
/// global facts with no weight (see [`render_within_ranked`]); when not
/// everything fits, the rest is replaced by ONE line saying how many were left
/// out, and the caller records as shown only `Rendered::shown`. `None` when
/// there is nothing to render.
pub fn render_within(items: &[RankedItem], budget: usize) -> Option<Rendered> {
    render_within_ranked(items, budget, &std::collections::BTreeSet::new())
}

/// [`render_within`], ranked for relevance (steps 31 and 32). A project's first
/// prompt is not known at session start, so relevance comes from whose fact it
/// is and from what the facts did here lately. Order, one place after the other:
///
/// 1. this project's own facts;
/// 2. the global heavy rules (irreversible, then costly);
/// 3. the global house-style rules;
/// 4. the global facts with no weight at all (no severity): reply habits, other
///    areas, experiments - last, so they only fill what is left.
///
/// Inside a place, a fact that fired in this project's own sessions lately
/// (`recent`: shown at a prompt or before a tool call, never counting a session
/// start) comes first, then the heavier, then id order. Field test 7: about 60
/// percent of a code task's block was noise while the project's own facts shared
/// slots with global style rules.
///
/// The cap and the "N did not fit" line are exactly [`render_within`]'s.
pub fn render_within_ranked(
    items: &[RankedItem],
    budget: usize,
    recent: &std::collections::BTreeSet<String>,
) -> Option<Rendered> {
    if items.is_empty() {
        return None;
    }
    let head: Vec<String> = vec![crate::render::FRAMING_LINE.to_string(), model::item::STANDING_RULES_HEADER.to_string()];
    // Claude Code keeps a long hook output in a file and shows the agent only
    // its first 2 KB (53 items, 16 KB, 6 visible), so the
    // order decides what is seen. The sort is stable: ids order what is left.
    let place = |r: &RankedItem| -> u8 {
        use model::item::Severity::{Costly, HouseStyle, Irreversible};
        match (r.item.project.is_some(), r.item.severity) {
            (true, _) => 0,
            (false, Some(Irreversible | Costly)) => 1,
            (false, Some(HouseStyle)) => 2,
            (false, None) => 3,
        }
    };
    let mut ordered: Vec<&RankedItem> = items.iter().collect();
    ordered.sort_by_key(|r| (place(r), !recent.contains(&r.id), r.item.severity.map_or(3u8, |s| s as u8)));
    let lines: Vec<String> = ordered.iter().map(|r| model::item::standing_line(&r.id, &r.item.text)).collect();
    let head_len: usize = head.iter().map(|l| l.len() + 1).sum();
    let all_len: usize = head_len + lines.iter().map(|l| l.len() + 1).sum::<usize>();
    // The note names the rules it hides, so its length depends on which rules
    // those are, and which are hidden depends on the room the note leaves.
    // Place the rules in `room`, write the note for what did not fit, and if
    // rules plus note are over the budget take the excess off the room and
    // place again. The room only ever shrinks, so this ends; the block is never
    // over `budget`, and `hidden` is what really is not in it.
    let mut room = if all_len <= budget { usize::MAX } else { budget };
    let (shown_at, note) = loop {
        let mut used = head_len;
        let mut shown_at: Vec<usize> = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            if used.saturating_add(line.len() + 1) > room {
                continue;
            }
            used += line.len() + 1;
            shown_at.push(at);
        }
        if shown_at.len() == ordered.len() {
            break (shown_at, None);
        }
        let hidden: Vec<Hidden> = (0..ordered.len())
            .filter(|at| !shown_at.contains(at))
            .map(|at| Hidden {
                id: &ordered[at].id,
                only_always: ordered[at].item.bindings.iter().all(|b| matches!(b, Binding::Always)),
            })
            .collect();
        let note = not_fit_note(&hidden);
        let total = used + note.len() + 1;
        if total <= budget || shown_at.is_empty() {
            break (shown_at, Some((note, hidden)));
        }
        room = used - (total - budget);
    };
    let mut out = head;
    let mut shown = Vec::new();
    for at in &shown_at {
        shown.push(ordered[*at].id.clone());
        out.push(lines[*at].clone());
    }
    let (hidden, hidden_ids) = match note {
        Some((note, hidden)) => {
            out.push(note);
            let first = hidden.iter().filter(|h| h.only_always).chain(hidden.iter().filter(|h| !h.only_always));
            (hidden.len(), first.map(|h| h.id.to_string()).collect())
        }
        None => (0, Vec::new()),
    };
    Some(Rendered { text: out.join("\n"), shown, hidden, hidden_ids })
}
