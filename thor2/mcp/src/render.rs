use super::*;

/// The most characters one `lookup` answer carries. Claude Code refuses a tool
/// result above its own limit (a lookup that returned 115k to 175k characters
/// was refused whole), so the answer is cut here, openly, before it gets there.
pub(crate) const LOOKUP_MAX_CHARS: usize = 20_000;

/// Left out of the cap for the lines that follow the hits (counts, notes).
pub(crate) const LOOKUP_NOTES_ROOM: usize = 1_500;

/// A cut hit keeps at least this much of its text.
pub(crate) const LOOKUP_MIN_TEXT_CHARS: usize = 300;

/// What the cut notice at the end of one hit may take, at most.
pub(crate) const LOOKUP_CUT_NOTICE_ROOM: usize = 120;

/// The text of a hit cut to `keep` characters, with the id and the way to read
/// the rest. Text that fits is returned unchanged.
pub(crate) fn cut_hit_text(id: &str, text: &str, keep: usize) -> String {
    let total = text.chars().count();
    if total <= keep {
        return text.to_string();
    }
    let first: String = text.chars().take(keep).collect();
    format!("{first} ... [cut, {} more characters of {id}: use get with id {id} for the rest]", total - keep)
}

/// The hit lines of one `lookup` answer (`head` is "id (Kind): ", then the
/// text), within `budget` characters. Rank and order are never touched: only
/// the text is shortened, and only as much as needed. The cap on a hit's text
/// is the largest one that makes everything fit, so a short rule always stays
/// whole and the long reports give way. Returns the lines and how many hits
/// were cut.
pub(crate) fn lookup_hit_lines(hits: &[(String, String, String)], budget: usize) -> (String, usize) {
    let longest = hits.iter().map(|(_, _, text)| text.chars().count()).max().unwrap_or(0);
    let cost = |cap: usize| -> usize {
        hits.iter()
            .map(|(_, head, text)| {
                let len = text.chars().count();
                head.chars().count() + len.min(cap) + 1 + if len > cap { LOOKUP_CUT_NOTICE_ROOM } else { 0 }
            })
            .sum()
    };
    let cap = if cost(longest) <= budget {
        longest
    } else {
        let (mut low, mut high) = (LOOKUP_MIN_TEXT_CHARS, longest);
        while low < high {
            let middle = (low + high).div_ceil(2);
            if cost(middle) <= budget {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        low
    };
    let mut out = String::new();
    let mut cut = 0;
    for (id, head, text) in hits {
        if text.chars().count() > cap {
            cut += 1;
        }
        out.push_str(head);
        out.push_str(&cut_hit_text(id, text, cap));
        out.push('\n');
    }
    (out, cut)
}

/// One revision as one history line: a refusal has no item body, so it names
/// the call the hook refused instead, which is what a reader needs to judge
/// whether the refusal was right.
pub(crate) fn history_line(rev: &model::store::Revision) -> String {
    let text = rev.item.as_ref().map(|i| i.text.clone()).unwrap_or_else(|| match (rev.kind.as_str(), &rev.refused_call) {
        ("gate_refused", Some(call)) => format!("refused call: '{call}'"),
        ("gate_refused", None) => "refused call: (the log kept no text for it)".to_string(),
        _ => "(no readable item body at this step)".to_string(),
    });
    let mut out = format!(
        "seq {} {} by {} [{}]: {}",
        rev.seq,
        rev.kind,
        rev.actor,
        &rev.rev_hash[..rev.rev_hash.len().min(12)],
        text
    );
    // Present only on a revision `gate::revise_weakening` judged a weakening
    // (see `store::because_reason`) - so the owner can see, right on this
    // line, why a rule that could refuse a write lost its teeth.
    if let Some(reason) = &rev.because {
        out.push_str(&format!(" (because: {reason})"));
    }
    // THOR's own mark (Q24), from the step's trial record - never from
    // anything a writer passes: an old contains check counted as a tooth
    // although the text does not name it, and the fragment it guards.
    if let Some(mark) = &rev.a4_old_stock {
        out.push_str(&format!(
            " (THOR: old contains check counted as a tooth although the text does not name it - {})",
            mark.describe()
        ));
    }
    // The rule as it stood at this step, so a weakening or a retract can be
    // read - and undone - without guessing what it took away.
    if let Some(stood) = rev.item.as_ref().and_then(model::store::rule_as_it_stood) {
        out.push_str(&format!("\n    as it stood: {stood}"));
    }
    out
}

/// The `history` reply. With `all` every event is one full line. Without it a
/// run of consecutive `item_served` events (hundreds, for a rule that fires
/// often, which drowned the refusals and revisions) is ONE line with the
/// count and the date range; every other event stays in full.
/// `lookup_hit_lines` for a query that IS the first hit's own id. Whoever types a whole id wants
/// that item: it is shown first and as whole as the limit allows, and every other hit (an item
/// that merely mentions the id) is shown short. Otherwise one such lookup brings the item
/// and then some 20,000 characters of long reports that name it.
pub(crate) fn lookup_lines_for(hits: &[(String, String, String)], budget: usize, exact_first: bool) -> (String, usize) {
    if !exact_first || hits.len() < 2 {
        return lookup_hit_lines(hits, budget);
    }
    let (first, rest) = hits.split_at(1);
    let mut short = String::new();
    let mut cut = 0;
    for (id, head, text) in rest {
        if text.chars().count() > LOOKUP_MIN_TEXT_CHARS {
            cut += 1;
        }
        short.push_str(head);
        short.push_str(&cut_hit_text(id, text, LOOKUP_MIN_TEXT_CHARS));
        short.push('\n');
    }
    let note = "(the query is this item's own id; the hits below only mention it and are shown short)\n";
    let room = budget.saturating_sub(short.chars().count() + note.len()).max(LOOKUP_MIN_TEXT_CHARS);
    let (mut out, first_cut) = lookup_hit_lines(first, room);
    out.push_str(note);
    out.push_str(&short);
    (out, cut + first_cut)
}

/// The answer of the `history` tool: the stretch the caller asked for (`since_seq`, `last`),
/// and never more than `HISTORY_MAX_CHARS`. When the limit cuts it, the NEWEST lines are kept
/// and the first line says how many older ones were left out and how to read them.
pub(crate) fn history_answer(log: &[model::store::Revision], args: &HistoryArgs) -> String {
    let from = args.since_seq.map_or(0, |since| log.iter().position(|r| r.seq >= since).unwrap_or(log.len()));
    let mut stretch = &log[from..];
    if let Some(last) = args.last {
        stretch = &stretch[stretch.len().saturating_sub(last)..];
    }
    if stretch.is_empty() {
        return format!(
            "no event of '{}' in that stretch ({} event(s) in all, seq {} to {})",
            args.id,
            log.len(),
            log.first().map_or(0, |r| r.seq),
            log.last().map_or(0, |r| r.seq)
        );
    }
    let whole = render_history(stretch, args.all);
    if whole.chars().count() <= HISTORY_MAX_CHARS {
        return whole;
    }
    let lines: Vec<&str> = whole.lines().collect();
    let mut kept = 0;
    let mut size = 0;
    for line in lines.iter().rev() {
        size += line.chars().count() + 1;
        if size > HISTORY_MAX_CHARS && kept > 0 {
            break;
        }
        kept += 1;
    }
    let dropped = lines.len() - kept;
    format!(
        "({dropped} older line(s) left out to keep this answer under {HISTORY_MAX_CHARS} characters; the newest {kept} follow. \
         For an older stretch pass since_seq and last, for example since_seq: {} with last: 20.)\n{}\n",
        stretch.first().map_or(0, |r| r.seq),
        lines[dropped..].join("\n")
    )
}

pub(crate) fn render_history(log: &[model::store::Revision], all: bool) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < log.len() {
        if !all && log[i].kind == "item_served" {
            let run = log[i..].iter().take_while(|r| r.kind == "item_served").count();
            let served = &log[i..i + run];
            let mut dates: Vec<&str> = served.iter().filter_map(|r| r.served_at.as_deref()).collect();
            dates.sort_unstable();
            let when = match (dates.first(), dates.last()) {
                (Some(a), Some(b)) if a == b => format!(", at {a}"),
                (Some(a), Some(b)) => format!(", {a} to {b}"),
                _ => String::new(),
            };
            out.push_str(&format!(
                "seq {}-{} item_served x{}{} (summarised; pass all: true for each one)\n",
                served[0].seq,
                served[run - 1].seq,
                run,
                when
            ));
            i += run;
            continue;
        }
        out.push_str(&history_line(&log[i]));
        out.push('\n');
        i += 1;
    }
    out
}

/// The most characters one `history` answer holds. A rule with a hundred refusals printed its
/// whole life, tens of thousands of characters, to read one stretch of it.
pub(crate) const HISTORY_MAX_CHARS: usize = 20_000;

/// The one answer when a code tool is called on a server that has no index.
/// Said plainly, because an empty result would read as "your code does not
/// contain that" - the silent-does-less failure this whole rebuild is against.
pub(crate) const NO_CODE_INDEX: &str = "this folder has no code to search. Code search only exists for a programming \
project (a git repository that THOR's install has read); a plain folder for a subject has none, so read its files \
directly and use lookup for what the memory holds. Nothing is wrong. If this is a programming project, run THOR's \
install from inside it, then ask the person to restart Claude Code";

/// "3" when the whole list is shown, "3 of 12" when the limit cut it.
pub(crate) fn shown_of(shown: usize, total: usize) -> String {
    match total > shown {
        true => format!("{shown} of {total}"),
        false => shown.to_string(),
    }
}

/// How stale this answer is, in one sentence. Defined once and shared by every
/// code tool: provenance is prose, not a boolean, and "the checkout could not
/// be read" is a different answer from "nothing drifted". Collapsing those two
/// is exactly how a stale hit reads as a fresh one.
pub(crate) fn drift_line(p: &serve::lookup::CodeProvenance) -> String {
    let drift = drift_of(p);
    match serve::lookup::other_checkout_line(p) {
        Some(other) => format!("{drift} {other}"),
        None => drift,
    }
}

pub(crate) fn drift_of(p: &serve::lookup::CodeProvenance) -> String {
    match &p.current_commit {
        Err(reason) => format!(
            "indexed at commit {}. The checkout could not be read just now ({reason}), so \
             whether it has moved on is UNKNOWN - open the real file before trusting a line \
             number.",
            p.indexed_commit
        ),
        Ok(current) if current == &p.indexed_commit && p.uncommitted_changed == Some(0) => {
            format!("indexed at commit {}, checkout matches.", p.indexed_commit)
        }
        Ok(current) => {
            let files = p
                .files_differ
                .map(|n| n.to_string())
                .unwrap_or_else(|| "an unknown number of".to_string());
            let dirty = p
                .uncommitted_changed
                .map(|n| n.to_string())
                .unwrap_or_else(|| "an unknown number of".to_string());
            format!(
                "indexed at commit {}, checkout at {current}: {files} file(s) differ and {dirty} \
                 carry uncommitted changes - open the real file before trusting a line number.",
                p.indexed_commit
            )
        }
    }
}
