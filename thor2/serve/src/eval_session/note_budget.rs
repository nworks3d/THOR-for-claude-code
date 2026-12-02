use super::*;

/// How much of the start note the session is shown at most, in bytes: Claude
/// Code keeps a hook output over `HOOK_OUTPUT_LIMIT_BYTES` in a file and shows
/// the agent only its first 2 KB, and a cut at that limit lost whole sections
/// without a word (the signals never arrived). The margin
/// is for the cut's own line; what rides in front of the note (the Stop ask,
/// the continue line) is taken off the budget (`start_note_after`).
pub const START_NOTE_BUDGET: usize = 9_300;

/// The sweep's share: `SWEEP_BOX_SECS`, or what is left of the hard limit when that is less.
pub(crate) fn sweep_budget() -> Duration {
    let own = Duration::from_secs(SWEEP_BOX_SECS);
    match HARD_END.with(|c| c.get()) {
        Some(end) => own.min(end.saturating_duration_since(Instant::now())),
        None => own,
    }
}

/// The most seconds an evaluation start spends on the false-block sweep, on
/// top of the machine pass's own time box.
pub const SWEEP_BOX_SECS: u64 = 12;

/// What the note lists in full. Every list shows its first `n` items; the rest
/// are counted and pointed at (`more_line`). `usize::MAX` is the whole list.
#[derive(Clone)]
pub(crate) struct Caps {
    pub(crate) judgement: usize,
    pub(crate) batch: usize,
    pub(crate) a4: usize,
    pub(crate) disputes: usize,
    pub(crate) blocks: usize,
    pub(crate) sweep: usize,
    pub(crate) crowded: usize,
    /// List THOR's own open points one by one, or only count them.
    pub(crate) points: bool,
    /// The compact form of the judgement and the re-read lists: what to do
    /// with an item is said once for the list and each item is one short line
    /// (its id, how often and where it fired last). The first thing given up
    /// when the note is too long: it cuts no item and hides no id.
    pub(crate) compact: bool,
}

impl Caps {
    pub(crate) fn all() -> Self {
        Caps {
            judgement: usize::MAX,
            batch: usize::MAX,
            a4: usize::MAX,
            disputes: usize::MAX,
            blocks: usize::MAX,
            sweep: usize::MAX,
            crowded: usize::MAX,
            points: true,
            compact: false,
        }
    }

    /// Give up the least actionable thing still shown: the open points first
    /// (they need nothing), then the probable false blocks, the A4 list, the
    /// sweep's rules, the disputes, the batch and the judgement - each from its
    /// far end. `false`
    /// when nothing is left to give up.
    pub(crate) fn shrink(&mut self, frozen: &Frozen) -> bool {
        // Take one off a list that shows more than `floor` items.
        fn one_above(cap: &mut usize, len: usize, floor: usize) -> bool {
            let shown = (*cap).min(len);
            if shown <= floor {
                return false;
            }
            *cap = shown - 1;
            true
        }
        let one = |cap: &mut usize, len: usize| one_above(cap, len, 0);
        // SHORTER BEFORE CUT: say it once per list, keep every item and id.
        if !self.compact {
            self.compact = true;
            return true;
        }
        if self.points {
            self.points = false;
            return true;
        }
        let blocks = frozen.machine.as_ref().and_then(|m| m.signals.as_ref()).map_or(0, |s| s.false_blocks.len());
        let sweep = frozen.machine.as_ref().and_then(|m| m.signals.as_ref()).map_or(0, |s| s.sweep.len());
        let disputes = frozen.dispute_list().len();
        // The sweep's rules and the disputes are both things the report is
        // held to: neither is cut to nothing while the other still shows two.
        one(&mut self.blocks, blocks)
            || one(&mut self.a4, frozen.a4_list().len())
            || one_above(&mut self.sweep, sweep, 3)
            || one_above(&mut self.disputes, disputes, 2)
            || one_above(&mut self.sweep, sweep, 1)
            || one_above(&mut self.disputes, disputes, 1)
            || one(&mut self.batch, frozen.batch().len())
            || one(&mut self.crowded, frozen.outranked.len())
            || one(&mut self.sweep, sweep)
            || one(&mut self.disputes, disputes)
            || one(&mut self.judgement, frozen.judgement.len())
    }
}

/// The line that stands where a list was cut: how many items it holds back and
/// where the whole note is. Never a silent cut.
pub(crate) fn more_line(held_back: usize, record: &str) -> String {
    format!(
        "\n      {held_back} more item(s) of this list are NOT shown here, to keep this note under the size Claude Code shows \
         whole - read them in the whole note: mcp__thor__get(id: \"{record}\")."
    )
}

/// The start note whole: N, and the lists with the exact call that settles
/// each item. It is the start record's own text, kept on the log in full
/// (`mcp__thor__get` on the record shows it). Rendered from the frozen lists
/// alone, so the note and the record can never name different items.
pub fn render_start_note(id: &str, frozen: &Frozen) -> String {
    render_note(id, frozen, &Caps::all())
}

/// The start note as the session is shown it: the whole note when it fits
/// `START_NOTE_BUDGET`, else with the least actionable items left out, from the
/// far end of each list, each cut saying how many it held back and where the
/// whole note is. What the session must act on comes first and a cut never
/// takes an item without saying so.
pub fn render_start_note_within(id: &str, frozen: &Frozen, budget: usize) -> String {
    let (note, _) = fit_note(id, frozen, budget);
    note
}

/// The note that fits `budget`, and the caps it took to fit.
pub(crate) fn fit_note(id: &str, frozen: &Frozen, budget: usize) -> (String, Caps) {
    let mut caps = Caps::all();
    loop {
        let note = render_note(id, frozen, &caps);
        if note.len() <= budget || !caps.shrink(frozen) {
            return (note, caps);
        }
    }
}

/// The lists of items that NEED ACTION which the start note, fitted to
/// `budget`, leaves out in part: "judgement", "batch", "A4 list" or
/// "disputes". The open points and the probable false blocks need nothing and
/// are not counted. Used by `thor_bugs`: a note that cannot show what it asks
/// for is a defect of THOR's, not of the user's work.
pub fn lists_cut(id: &str, frozen: &Frozen, budget: usize) -> Vec<&'static str> {
    let (_, caps) = fit_note(id, frozen, budget);
    let mut cut = Vec::new();
    if frozen.judgement.len() > caps.judgement {
        cut.push("judgement");
    }
    if frozen.batch().len() > caps.batch {
        cut.push("batch");
    }
    if frozen.a4_list().len() > caps.a4 {
        cut.push("A4 list");
    }
    if frozen.dispute_list().len() > caps.disputes {
        cut.push("disputes");
    }
    if frozen.outranked.len() > caps.crowded {
        cut.push("crowded places");
    }
    cut
}

/// The lists `lists_cut` names, but only when the cut is NOT a deliberate one:
/// a cut with the whole note on the record (every id of the lists in it) and a
/// pointer to it in the shown note is how the note is meant to work. What is
/// left is a real defect of THOR's: the shown note has no pointer, or the whole
/// note does not hold an item of the lists.
pub fn lists_cut_without_a_way_to_the_rest(id: &str, frozen: &Frozen, budget: usize) -> Vec<&'static str> {
    let cut = lists_cut(id, frozen, budget);
    if cut.is_empty() {
        return cut;
    }
    let shown = render_start_note_within(id, frozen, budget);
    let whole = render_start_note(id, frozen);
    let ids = frozen
        .judgement
        .iter()
        .map(String::as_str)
        .chain(frozen.batch().iter().map(String::as_str))
        .chain(frozen.a4_list().iter().map(String::as_str))
        .chain(frozen.dispute_list().iter().map(|d| d.id.as_str()));
    match way_to_the_rest_is_missing(&shown, &whole, id, ids) {
        true => cut,
        false => Vec::new(),
    }
}

/// Whether a cut note leaves the session no way to the rest: the shown note
/// does not point at the record (`mcp__thor__get(id: "<record>")`), or the
/// whole note does not hold one of the listed ids.
pub(crate) fn way_to_the_rest_is_missing<'a>(shown: &str, whole: &str, record: &str, ids: impl Iterator<Item = &'a str>) -> bool {
    let pointer = format!("mcp__thor__get(id: \"{record}\")");
    !shown.contains(&pointer) || ids.into_iter().any(|item| !whole.contains(&format!("'{item}'")))
}

/// Whether the evaluation has nothing on any of its lists: THOR has finished
/// deciding, and there is no item to judge, no batch, no A4 list, no dispute,
/// no sweep item or probable false block, no crowded place, no open point, and
/// no hook failure or version skew to report. Such an evaluation is filed at
/// once with a one-line report.
pub fn nothing_to_do(frozen: &Frozen) -> bool {
    only_light_lists(frozen) && frozen.judgement.is_empty() && frozen.reread.is_empty() && !has_said(frozen)
}

pub(crate) fn has_said(frozen: &Frozen) -> bool {
    frozen.said.as_ref().is_some_and(|s| s.total > 0)
}

/// THOR has finished deciding and every list except the three light ones
/// (judgement, pinned re-read, owner messages) is empty, with quiet signals.
pub(crate) fn only_light_lists(frozen: &Frozen) -> bool {
    let Some(machine) = frozen.machine.as_ref().filter(|_| frozen.decided()) else { return false };
    let quiet_signals = machine.signals.as_ref().is_none_or(|s| {
        s.sweep.is_empty()
            && s.false_blocks.is_empty()
            && s.owner_asked.is_empty()
            && s.hook_failures == 0
            && s.skew_events == 0
            && s.host_wide_failures == 0
    });
    frozen.batch().is_empty()
        && frozen.a4_list().is_empty()
        && frozen.dispute_list().is_empty()
        && frozen.outranked.is_empty()
        && frozen.open_points.is_empty()
        && machine.points.is_empty()
        && quiet_signals
}

/// Whether the evaluation is a SHORT one: something to judge, a pinned note to
/// re-read and/or owner messages are on its lists, and nothing else is.
pub fn short_evaluation(frozen: &Frozen) -> bool {
    only_light_lists(frozen) && !nothing_to_do(frozen)
}

/// The line the Stop ask carries for a short evaluation: the complete steps,
/// in the order the filing gate checks them, so the routine file is not read.
/// `None` when the evaluation is not short.
pub fn short_evaluation_line(frozen: &Frozen) -> Option<String> {
    if !short_evaluation(frozen) {
        return None;
    }
    let report_id = report_id_named(frozen);
    let project = &frozen.project;
    let mut steps: Vec<String> = Vec::new();
    if !frozen.judgement.is_empty() {
        steps.push(format!(
            "For EACH item to judge in the note below: mcp__thor__get(id: \"<id>\", fired: true), check it is still TRUE \
             (revise it if not), then mcp__thor__mark(id: \"<id>\") if it belonged where it fired, or \
             mcp__thor__mark(id: \"<id>\", noise: true) if not. If you cannot judge one honestly, add the tag '{}<id>:<reason>' \
             to the report instead.",
            model::store::NOT_JUDGEABLE_TAG_PREFIX
        ));
    }
    if !frozen.reread.is_empty() {
        steps.push(
            "For EACH pinned note to re-read: mcp__thor__get(id: \"<id>\"), then mcp__thor__mark(id: \"<id>\") if it is still \
             right, or mcp__thor__revise(id: \"<id>\", text: \"<its text made right, or shorter>\"). Never unpin it, never mark it noise."
                .to_string(),
        );
    }
    if let Some(said) = frozen.said.as_ref().filter(|s| s.total > 0) {
        steps.push(format!(
            "Run `{}`, read every line, store what should hold later (mcp__thor__lookup first, then mcp__thor__remember or \
             mcp__thor__revise), and write a line `MISTAKES:` in the report with one line per mistake (`MISTAKES: none` if none).",
            said.command
        ));
    }
    steps.push(format!(
        "Ask yourself: what would you change about THOR, from what happened in this project? Every answer is fixed now \
         (what changed), a line `{}` in the report (one line per change to THOR; example: `{}`), or one-off (which \
         circumstance, and why it is gone). With nothing to change, write `THOR-CHANGE: none`; the report is refused \
         without one of these lines.",
        model::store::THOR_CHANGE_FORMAT,
        model::store::THOR_CHANGE_EXAMPLE
    ));
    steps.push("End the turn once, so THOR can check your calls; the report is refused before that.".to_string());
    steps.push(format!(
        "File the report: mcp__thor__remember(id: \"{report_id}\", kind: \"report\", project: \"{project}\", \
         tags: [\"evaluation-report\"], text: \"<your summary in plain words: what you judged, re-read or stored, and \
         the THOR-CHANGE line>\")."
    ));
    let numbered: Vec<String> = steps.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect();
    Some(format!(
        "[THOR] THIS EVALUATION IS SHORT (only items to judge, pinned notes to re-read and/or owner messages; no batch, A4 \
         list, dispute, sweep item, crowded place or open point), so you do not have to read the routine file. Do these in \
         order, with the THOR tools themselves (a call from a shell or a script settles nothing): {} THOR writes the \
         machine section of the report itself, and the turn cannot end until a report that counts is on file.",
        numbered.join(" ")
    ))
}

/// The words in front of the part of the Stop ask that sends the session to the routine file.
/// `evaluation_ask` writes them and `without_routine` looks for them, so they are one constant.
pub const ASK_BEFORE_FINISH: &str = "before you finish: ";

/// The words that end that part: the sentence that says the turn is held.
pub const ASK_TURN_CANNOT_END: &str = "A turn cannot end";

/// The words that tell the session to read the routine file, up to the place
/// the short path replaces them (see `ask_with_note`).
pub(crate) fn without_routine(ask: &str) -> String {
    let end = format!(" {ASK_TURN_CANNOT_END}");
    match (ask.find(ASK_BEFORE_FINISH), ask.find(&end)) {
        (Some(a), Some(b)) if a + ASK_BEFORE_FINISH.len() <= b => {
            format!("{}the steps are below.{}", &ask[..a + ASK_BEFORE_FINISH.len()], &ask[b..])
        }
        _ => ask.to_string(),
    }
}

/// The day (`YYYY-MM-DD`) the evaluation started.
pub(crate) fn start_date(frozen: &Frozen) -> String {
    crate::time::iso8601_from_unix(frozen.started_unix).chars().take(10).collect()
}

/// The id every text names for this evaluation's report: the first free id
/// at the start (`Frozen::report_id`), or the plain `eval-<project>-<date>`
/// for a record written before that field existed.
pub fn report_id_named(frozen: &Frozen) -> String {
    match frozen.report_id.is_empty() {
        true => format!("eval-{}-{}", frozen.project, start_date(frozen)),
        false => frozen.report_id.clone(),
    }
}

/// The first free report id RIGHT NOW for `frozen`'s evaluation: what a Stop
/// that holds the turn names, so a record that predates `Frozen::report_id`
/// is not told an id an earlier report already holds.
pub fn free_report_id_now(store: &EventStore, frozen: &Frozen) -> String {
    model::store::free_evaluation_report_id(store, &frozen.project, &start_date(frozen))
}

/// The day (`YYYY-MM-DD`) the evaluation `frozen` records started: the date
/// part of every report id it names.
pub fn started_on(frozen: &Frozen) -> String {
    start_date(frozen)
}

/// The first line of the Stop ask and of the start note when `nothing_to_do`:
/// says so, gives the one call that files the report at once, and says the
/// routine file does not have to be read for it. `None` when something is on
/// a list. The guarantees stay: the report is filed with the THOR tool, THOR
/// writes the machine section itself, and the turn is held until a report that
/// counts is on file.
pub fn nothing_to_do_line(frozen: &Frozen) -> Option<String> {
    if !nothing_to_do(frozen) {
        return None;
    }
    let report_id = report_id_named(frozen);
    let project = &frozen.project;
    Some(format!(
        "[THOR] NOTHING IS ON THIS EVALUATION'S LISTS (no item to judge, no pinned note to re-read, no teeth batch, no A4 list, no dispute, no sweep item, \
         no crowded place, no open point), so you do not have to read the routine file for it. File the report at once with \
         the THOR tool: mcp__thor__remember(id: \"{report_id}\", kind: \"report\", project: \"{project}\", \
         tags: [\"evaluation-report\"], text: \"<one or two plain sentences: nothing was on the lists, so nothing was judged \
         or repaired>\"). THOR writes the machine section of the report itself, and the turn cannot end until a report \
         that counts is on file."
    ))
}
