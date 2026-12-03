use super::*;

/// The start note of `start`, as the session is shown it: rendered from its
/// frozen lists, exactly as when it started, within `START_NOTE_BUDGET`.
pub fn start_note(start: &EvaluationStart) -> String {
    start_note_after(start, 0)
}

/// `start_note` for a text that goes out with `in_front` bytes of other words
/// before it (the Stop ask, the continue line): the same size limit holds for
/// the two together.
pub fn start_note_after(start: &EvaluationStart, in_front: usize) -> String {
    render_start_note_within(&start.id, &start.frozen, START_NOTE_BUDGET.saturating_sub(in_front))
}

/// The Stop ask with the start note beside it. When the evaluation has
/// nothing on its lists (`nothing_to_do_line`), that line comes FIRST, in front
/// of the ask, and is not repeated at the top of the note.
pub fn ask_with_note(ask: &str, start: &EvaluationStart) -> String {
    // A SHORT evaluation: the steps follow the ask (so what the ask opens with
    // stays first) and the ask no longer sends the session to the routine file.
    if let Some(line) = short_evaluation_line(&start.frozen) {
        let ask = without_routine(ask);
        let note = start_note_after(start, ask.len() + line.len() + 4);
        return format!("{ask}\n\n{line}\n\n{note}");
    }
    let front = nothing_to_do_line(&start.frozen);
    let in_front = ask.len() + front.as_ref().map_or(0, |l| l.len() + 2) + 2;
    let note = start_note_after(start, in_front);
    let note = match &front {
        Some(line) => note.strip_prefix(&format!("{line}\n\n")).unwrap_or(&note).to_string(),
        None => note,
    };
    match front {
        Some(line) => format!("{line}\n\n{ask}\n\n{note}"),
        None => format!("{ask}\n\n{note}"),
    }
}

/// The ask of a turn held AGAIN for an evaluation that is already open, in under about 1.2 kB:
/// how many times it was asked and since when, what is still owed in one line each, and the exact
/// call that prints the whole ask and the lists once more. The full text is for the first hold;
/// repeating its 5 to 6 kB at every turn only taught the assistant to skim it.
pub fn short_ask(store: &EventStore, start: &EvaluationStart, asked: u32, since: &str, command: &str) -> String {
    let mut owed: Vec<String> = Vec::new();
    let read = (|| -> anyhow::Result<_> {
        Ok((
            model::store::evaluation_judgement_owed(store, start, &[])?.owed,
            model::store::evaluation_reread_owed(store, start)?.owed,
            model::store::evaluation_frozen_batch_owed(store, start)?,
            model::store::evaluation_frozen_disputes_owed(store, start)?,
        ))
    })();
    let (judgement, reread, batch, disputes) = match read {
        Ok(lists) => lists,
        Err(error) => {
            owed.push(format!("what is still owed could not be checked: the log cannot be read ({error})"));
            Default::default()
        }
    };
    if let Some(id) = judgement.first() {
        owed.push(format!("{} item(s) without a verdict, for example '{id}' (mark it, or skip it with a not-judgeable tag)", judgement.len()));
    }
    if let Some(id) = reread.first() {
        owed.push(format!("{} pinned note(s) not re-read, for example '{id}' (get it, then mark it or revise its text)", reread.len()));
    }
    if let Some((id, _)) = batch.first() {
        owed.push(format!("{} rule(s) of the batch still undecided, for example '{id}'", batch.len()));
    }
    if let Some((id, _)) = disputes.first() {
        owed.push(format!("{} dispute(s) not verified, for example '{id}'", disputes.len()));
    }
    // While THOR has not finished its own pass over the old rules the batch is not known yet and
    // a filing is refused, so "nothing is left, file the report" would send the session straight
    // into that refusal.
    let owed = match (start.frozen.decided(), owed.is_empty()) {
        (false, _) => format!("- {}", model::store::STILL_DECIDING),
        (true, true) => "- nothing on the lists is left: file the report".to_string(),
        (true, false) => owed.iter().map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n"),
    };
    format!(
        "[THOR] The evaluation of '{}' is still open (started {}) and its report is not filed: asked {asked} time(s), the first {since}. \
         This turn is held for it: file the report in this turn.\nStill owed:\n{owed}\n\
         The whole ask and the lists again: call the Skill tool with skill \"{command}\" (the owner can type /{command}); \
         the evaluation is open, so it starts nothing new.",
        start.frozen.project,
        crate::time::iso8601_from_unix(start.frozen.started_unix),
    )
}

/// What the session is told when it opens the routine while an evaluation
/// of `project` is already open: where, since when, and - when it is this
/// session's own - the start note again.
pub fn continue_note(start: &EvaluationStart, this_session: bool) -> String {
    let when = crate::time::iso8601_from_unix(start.frozen.started_unix);
    if this_session {
        let line = format!(
            "[THOR] an evaluation of {} is already open since log seq {} (started {when} in this session) - continue \
             it: the start note is repeated below.\n\n",
            start.frozen.project, start.frozen.started_seq
        );
        let note = start_note_after(start, line.len());
        format!("{line}{note}")
    } else {
        format!(
            "[THOR] an evaluation of {} is already open since log seq {} (started {when} in another session) - \
             continue it there: nothing was started here.",
            start.frozen.project, start.frozen.started_seq
        )
    }
}

/// What the session is told when it opens the routine while no evaluation
/// of `project` is due and none is open: nothing starts.
pub fn not_due_note(project: &str) -> String {
    format!("[THOR] no evaluation of {project} is due yet - nothing to do.")
}

/// Close the evaluation `start` records as VOID: `outside` is
/// the write to one of its frozen items that came from outside an attested
/// THOR call of it. One more `fact_revised` by `eval-machine` on the start
/// record (`model::store::record_evaluation_void`); from then on it is no
/// longer open, so the next start signal - the next Stop ask - starts a fresh
/// evaluation with a fresh list. Called by the tool server when a filing
/// meets such a write. `None` when the record could not be written (a store
/// held read-only): the filing is refused all the same, and the next filing
/// attempt closes it.
pub fn void(store: &mut EventStore, start: &EvaluationStart, outside: &model::store::FrozenVoid) -> Option<EvaluationStart> {
    model::store::record_evaluation_void(store, eval_machine(), start, outside).ok()
}
