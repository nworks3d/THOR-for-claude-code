use super::*;

/// The value of a read of the log, or the filing gate's refusal when the log cannot be read.
macro_rules! or_refuse {
    ($read:expr) => {
        match $read {
            Ok(value) => value,
            Err(error) => return Some(unreadable_log_refusal(&error)),
        }
    };
}

/// THE GATE ITSELF. `None` for every write that is not an evaluation report
/// (`item.kind != Kind::Report`, or a `Report` with no
/// `EVALUATION_REPORT_TAG`) - untouched. For one that is, every condition is
/// computed fresh from the event log; `Some(refusal)` names every condition
/// that is not yet met, with the concrete action that settles it, never just
/// the first one found (the same "collect every problem, not just the first"
/// stance `gate::declare_inner`'s own doc comment explains and measures).
///
/// IN ORDER:
/// - `ctx: None` - the write brings no filing context (`FilingContext`): the
///   model CLI, a replica's drain, a one-off binary, a test without an
///   attested fixture, the tool server on a side door. REFUSED, never waived:
///   such a report could never count.
/// - the evaluation is void, or an item on its frozen lists (or its start
///   record) was written in its window outside an attested THOR call of the
///   evaluating session and not by one of THOR's own actors: refused -
///   an evaluation whose list was changed behind it cannot count. The tool
///   server then closes the start record as void (`record_evaluation_void`).
/// - THOR's machine pass has not finished (the start record holds no batch:
///   the hook was killed between its two writes): nothing can be filed yet,
///   and the session's next Stop finishes the pass.
/// - the frozen judgement list (`evaluation_judgement_owed`) and the frozen
///   batch and A4 list (`evaluation_frozen_batch_owed`) are settled. Only the
///   frozen ids are read. Every verdict and every write that settles one is
///   judged by its RECORDED attestation; a write of the filing turn has none
///   yet, counts as not yet attested, and the refusal says to end the turn
///   once (`TURN_NOT_ENDED`).
pub(super) fn check_evaluation_report_filing(store: &EventStore, item: &Item, ctx: Option<&FilingContext>) -> Option<Refusal> {
    if !gate::is_evaluation_report(item) {
        return None;
    }
    let Some(ctx) = ctx else {
        return Some(unattested_filing_refusal(
            "this write carries no filing context: no THOR tool call with an open evaluation behind it is making it",
        ));
    };
    let start = &ctx.start;
    if item.project.as_deref() != Some(start.frozen.project.as_str()) {
        return Some(Refusal {
            kind: Default::default(),
            problem: format!(
                "this evaluation report is scoped to '{}', but the evaluation this session has open ('{}') is of '{}'",
                item.project.as_deref().unwrap_or("no project"),
                start.id,
                start.frozen.project
            ),
            fix: format!("file it with project '{}', the project the open evaluation is of", start.frozen.project),
        });
    }
    if let Some(void) = &start.frozen.void {
        return Some(changed_behind_refusal(void));
    }
    // A log that cannot be read cannot show what is still owed: every list below is read with
    // `or_refuse!`, so the report is refused, never let through as "nothing owed".
    let written = or_refuse!(frozen_writes_in_window(store, start, None));
    if let Some(outside) = written.outside.first() {
        return Some(changed_behind_refusal(outside));
    }
    if !start.frozen.decided() {
        return Some(Refusal {
            kind: Default::default(),
            problem: format!("this evaluation report cannot be filed yet: {STILL_DECIDING}"),
            fix: "nothing to file yet: the next Stop finishes THOR's pass over the old rules and shows the start note \
                  with the batch - do what it lists, then file this report again"
                .to_string(),
        });
    }
    let mut missing: Vec<String> = Vec::new();

    let judgement = or_refuse!(evaluation_judgement_owed(store, start, &item.tags));
    if !judgement.owed.is_empty() {
        let named = judgement.owed.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
        missing.push(format!(
            "{} item(s) fired in this session (or, on the list, in another session of this project) \
             before this evaluation started (log position {}) and still owe a \
             judgement - each had fired in {JUDGEMENT_DEBT_AFTER}+ sessions since its last verdict by then: {named}. This \
             list was fixed when the evaluation started and cannot grow: nothing that fires after that is this \
             report's to settle. Only a verdict this session gives \
             through the THOR tool itself counts - one from another session, or from a shell or a script, settles \
             nothing - and a verdict given in this turn counts once the turn has ended (THOR checks it against the \
             session's transcript at the Stop), so end the turn once before filing again. For each one, read where \
             it fired (`get` shows the item) and decide whether it belonged there: mcp__thor__mark(id: \"<id>\") when it \
             did, mcp__thor__mark(id: \"<id>\", noise: true) when it did not. If you cannot honestly judge one \
             here, do not guess - add the tag '{NOT_JUDGEABLE_TAG_PREFIX}<id>:<reason>' to this report (a reason \
             of at least {NOT_JUDGEABLE_REASON_MIN_CHARS} characters); it then stays owed store-wide instead. A \
             verdict you did not read the item for is a false record, and it is worse than the debt",
            judgement.owed.len(),
            start.frozen.started_seq
        ));
    }

    // THE PINNED NOTES TO RE-READ: the ones the start record froze. A pinned note
    // is the owner's standing choice, so what is asked of it is a re-read: a
    // useful mark (still right, still needed at every start) or a rewrite of its
    // text (made right, or shorter). Never an unpin, and nothing else settles one.
    let reread = or_refuse!(evaluation_reread_owed(store, start));
    if !reread.owed.is_empty() {
        let named = reread.owed.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
        let mut unpinned = if reread.unpinned.is_empty() {
            String::new()
        } else {
            let ids = reread.unpinned.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
            format!(
                " {ids} was unpinned by this session without the owner's own words: that is never an outcome of a re-read \
                 and settles nothing - pin it again with mcp__thor__pin(id: \"<id>\") and then confirm or rewrite it."
            )
        };
        if !reread.unread.is_empty() {
            let ids = reread.unread.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
            unpinned.push_str(&format!(
                " {ids} got a useful mark, but this session never read the note with mcp__thor__get after the evaluation \
                 started, so the mark is a rubber stamp and settles nothing: read the note with get, then confirm or rewrite it."
            ));
        }
        missing.push(format!(
            "{} pinned note(s) on this evaluation's frozen re-read list (at most {EVALUATION_REREAD_LIST}, fixed when the \
             evaluation started) have not been re-read: {named}.{unpinned} A pinned note is the owner's standing choice, so \
             it is re-read, never unpinned. For each one read it (mcp__thor__get) and do exactly ONE of two things with the \
             THOR tool itself: mcp__thor__mark(id: \"<id>\") when it is still right and still needed at every session start, \
             or mcp__thor__revise(id: \"<id>\", ...) with its text made right, or shorter. If you think it should not be \
             pinned at all, say so in the report for the owner and leave it pinned - do not unpin it, and do not mark it \
             noise (that is refused). A mark settles it only after you read the note with get in this evaluation. A tag, a \
             reason or an unpin of your own settles nothing, and a mark or a revise of this turn counts once the turn has \
             ended",
            reread.owed.len()
        ));
    }

    // THE BATCH AND THE A4 LIST: the ones the start record holds - a rule on
    // them that settles never pulls the next owed rule in, so the lists the
    // session was shown at the start are the whole of what it is held to.
    let owed_now = or_refuse!(evaluation_frozen_batch_owed(store, start));
    if !owed_now.is_empty() {
        let named = owed_now.iter().map(|(id, why)| format!("'{id}' ({why})")).collect::<Vec<_>>().join(", ");
        let later = match start.frozen.batch_later {
            0 => String::new(),
            n => format!(
                " {n} more rule(s) in the same state are not this report's to settle: they stay owed, doctor names \
                 them, and a later evaluation asks for them first."
            ),
        };
        let first = &owed_now[0].0;
        missing.push(format!(
            "{} rule(s) on this evaluation's frozen lists (the batch of at most {EVALUATION_TEETH_BATCH} rules that \
             need your fix and the A4 list of at most {EVALUATION_A4_LIST} whose text must name its check's literal, \
             both fixed by THOR's pass at the start) apply to this project (its own or global) and have no current \
             verdict from THOR's trial: {named}.{later} What settles one, and nothing else does: THOR's trial, run on \
             the rule as it stands. See what it decides with `{}` - it prints the registered working copy it used, \
             every attempt, and a rule, a note, or the one fix you have to make yourself - then run the same command \
             with --apply to write the rule or the note it decided. Or mcp__thor__revise with only the rule's id, \
             which runs the same trial and writes its verdict (a DEMOTION line of the start note is the exception: a bare \
             revise changes nothing a trial reads, so use that line's two exits - its retest command with --apply to \
             accept the demotion, or the narrowing revise it shows to keep the tooth). A tag, a reason, an open point, \
             a refusal on record or a probe settles nothing. Retract the rule with a reason if it is simply wrong",
            owed_now.len(),
            retest_command_for(store.path().as_deref(), first)
        ));
    }

    // THE DISPUTES TO VERIFY: the ones the start record froze. Settled by the
    // agent's own revise of the rule - the real check, or its reason restated.
    let disputes_owed = or_refuse!(evaluation_frozen_disputes_owed(store, start));
    if !disputes_owed.is_empty() {
        let named = disputes_owed.iter().map(|(id, why)| format!("'{id}' ({why})")).collect::<Vec<_>>().join(", ");
        missing.push(format!(
            "{} dispute(s) on this evaluation's frozen dispute list (at most {EVALUATION_DISPUTE_LIST}, fixed by THOR's \
             pass at the start) have not been verified: {named}. A dispute named a span that may change or a call that \
             is legitimate, and that is why the rule is a note or refuses real calls; an audit found 7 of 11 such \
             disputes wrong. For each one open the rule and the file or command it is about and decide whether the \
             disputed literal IS what the rule is about. If it is, hang the real check with mcp__thor__revise(id: \"<id>\", \
             check_kind: \"forbidden\", check_literals: [\"<the literal>\"]) - or check_kind \"contains\" with \
             check_path and check_literal for a file - and name the literal in the rule's text. If it is only an \
             incidental span, confirm it with mcp__thor__revise(id: \"<id>\", because: \"<why this span may change \
             while the rule stays true, at least {DISPUTE_REASON_MIN_CHARS} characters>\") (a shorter reason is refused). Either \
             call settles it, and so does retracting the rule with a reason when it is simply wrong; a tag, a note elsewhere or a \
             report that says it was checked settles nothing",
            disputes_owed.len()
        ));
    }

    // THE CROWDED PLACES: the ones the start record froze, settled only by a
    // real fold, move or retract that brings the place back to what a block
    // shows. A tag, a reason or a line in the report settles nothing.
    let crowded_owed = or_refuse!(evaluation_outranked_owed(store, start));
    if !crowded_owed.is_empty() {
        let named = crowded_owed
            .iter()
            .map(|(label, ids)| {
                let listed = ids.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ");
                if label == STANDING_PLACE_LABEL {
                    format!(
                        "'{label}' ({} pinned facts do not fit in the {} bytes a session start carries and are cut from \
                         it, so they are silent: {listed}; make the block fit - first SHORTEN the text of a pinned note with \
                         revise (this always works, and a revise that only shortens one is never refused), then FOLD two that \
                         say the same (rewrite the older pinned note to carry the point, then within the hour retract the \
                         other with a reason naming that survivor's id as a whole word), and only then a take-down on the owner's own words - until nothing is cut)",
                        ids.len(),
                        crate::item::STANDING_BLOCK_LIMIT_BYTES
                    )
                } else {
                    format!("'{label}' ({} facts: {listed})", ids.len())
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        missing.push(format!(
            "{} crowded place(s) on this evaluation's frozen list (at most {EVALUATION_OUTRANKED_LIST}, fixed by THOR at \
             the start) still hold more than the {} facts one block shows, so the lowest ranked of them are outranked and \
             never shown at their moment: {named}. Make room by doing one of three things to the occupants, until each \
             place holds {} or fewer: FOLD - revise one occupant to carry another's point, then retract the other with a \
             reason naming the survivor; MOVE - revise one occupant's bindings to the narrower file or command it is \
             really about; RETRACT - retract one that is stale, with a reason saying what changed. A fact with no check \
             gives way before a rule whose check can refuse, and a true check is never cleared to get past this. A tag, a \
             reason or a line in the report settles nothing",
            crowded_owed.len(),
            crate::item::MAX_ITEMS,
            crate::item::MAX_ITEMS
        ));
    }

    // WHAT THE OWNER SAID: with a message on the frozen list, the report is held
    // until THOR saw, in this session's own transcript, the command that prints
    // the list run after the evaluation started. Reading it well and storing
    // the wishes in it is the writer's own judgement, which THOR cannot check.
    if let Some(said) = start.frozen.said.as_ref().filter(|s| s.total > 0) {
        if !said_printed(store, start) {
            missing.push(format!(
                "{} message(s) the owner typed since the previous evaluation are on this evaluation's frozen list, and THOR \
                 did not see in this session's transcript the command that prints them run after the evaluation started. Run \
                 `{}` (it prints the list, oldest first), read it, and for every message that says how the owner wants \
                 something done in a way that should still hold in a later conversation, look it up first (mcp__thor__lookup) \
                 and then store it or correct the note that already holds it (mcp__thor__remember or mcp__thor__revise). \
                 Then file this report again; THOR reads the transcript when you file, and if the call is not on disk yet, \
                 end the turn once first. Saying in the report that you read it settles nothing",
                said.total, said.command
            ));
        }
        if !has_mistakes_line(&item.text) {
            let misplaced = misplaced_mistakes_line(&item.text).map_or(String::new(), |l| {
                format!(
                    ". The line `{}` holds `MISTAKES:` but something stands before it: remove what stands before `MISTAKES:` \
                     (a number such as `5.`, a word, a heading mark) so the line begins with `MISTAKES:`",
                    l.trim()
                )
            });
            missing.push(format!(
                "this evaluation's frozen list of what the owner said is not empty, so the report's own text must hold a line \
                 that starts with `MISTAKES:` (the exact form: a line whose first characters are `MISTAKES:`, with no number \
                 or other word before it; a list dash or a heading mark is tolerated). Add it: under it one line per mistake \
                 (where the owner had to correct you, say something twice or have something undone), each with what it was \
                 and the id of the rule that now prevents it, or one sentence on why it needs none (a one-off). With nothing \
                 found, write `MISTAKES: none`. THOR checks that the line is there, not what it says{misplaced}"
            ));
        }
    }

    // THOR-CHANGE LINES: every one must have its three fields, and a report of
    // an evaluation with something to do carries at least one (`none` counts).
    // THOR checks that the line is there, not that it is true.
    let agent_text = gate::agent_section(&item.text);
    let change_lines = thor_change_lines(agent_text);
    for line in &change_lines {
        if let ThorChangeLine::Malformed(text) = line {
            missing.push(format!(
                "the line `{text}` does not have three fields. Write it as `{THOR_CHANGE_FORMAT}`, all three parts filled and separated by `|`, for example `{THOR_CHANGE_EXAMPLE}`"
            ));
        }
    }
    if ctx.thor_change_required && change_lines.is_empty() {
        missing.push(format!(
            "the report's own text holds no line that starts with `THOR-CHANGE:`. Add one line per change to THOR that this project's own work called for, as `{THOR_CHANGE_FORMAT}`; with nothing to change, write `THOR-CHANGE: none`. THOR checks that the line is there, not that it is true"
        ));
    }

    // WRITES OF THE FILING TURN: stamped as this session's own THOR calls,
    // not verified yet. They count as not yet attested, and ending the turn
    // once is the whole of what settles them.
    let mut unverified: Vec<String> =
        judgement.unverified.iter().map(|(id, seq)| format!("'{id}' (its verdict at log seq {seq})")).collect();
    unverified.extend(reread.unverified.iter().map(|(id, seq)| format!("'{id}' (its re-read at log seq {seq})")));
    unverified.extend(written.pending.iter().map(|(id, seq)| format!("'{id}' (written at log seq {seq})")));
    if !unverified.is_empty() {
        missing.push(format!(
            "{} write(s) of this turn on this evaluation's lists are not checked yet: {}. {TURN_NOT_ENDED} - THOR reads \
             each call back from this session's transcript at the Stop, and until then it counts as not yet attested. \
             (When you filed, THOR already tried to read each rule write back from the transcript and attested those \
             it could; what is named here is a verdict, which waits for the Stop by design, or a call whose lines \
             were not all on disk yet)",
            unverified.len(),
            unverified.join(", ")
        ));
    }
    // WRITES OF ANOTHER SESSION: an attested one is credited to
    // that session and voids nothing; one not checked yet is checked against
    // that session's transcript at THIS session's next Stop.
    if !written.foreign_pending.is_empty() {
        let named = written
            .foreign_pending
            .iter()
            .map(|(id, seq, other)| format!("'{id}' (written at log seq {seq} by session {other})"))
            .collect::<Vec<_>>()
            .join(", ");
        missing.push(format!(
            "{} write(s) by another session on this evaluation's lists are not checked yet: {named}. THOR checks each \
             one against that session's transcript at this session's next Stop: end the turn once, then file again - \
             an attested one counts as settled by that session, never as a void of this evaluation",
            written.foreign_pending.len()
        ));
    }

    if missing.is_empty() {
        return None;
    }
    Some(Refusal {
        kind: Default::default(),
        problem: format!("this evaluation report cannot be filed yet: {}", missing.join("; ")),
        fix: "settle every item named above by doing the work it names, then file this report again - each \
              condition is computed fresh from the log and from the items themselves, never from what this \
              report's own text says, so nothing here can be answered by rewording the report or by relabelling \
              in bulk. For a write that is only waiting to be checked, ending the turn once is the whole of it"
            .to_string(),
    })
}

/// What a filing is told when the log cannot be read: what is still owed cannot be checked, so
/// nothing is filed.
fn unreadable_log_refusal(error: &dyn std::fmt::Display) -> Refusal {
    Refusal {
        kind: Default::default(),
        problem: format!("this evaluation report cannot be filed: the log cannot be read ({error}), so what is still owed cannot be checked"),
        fix: "nothing to settle in the report: the store itself needs attention - run doctor, then file again".to_string(),
    }
}

/// The filing gate's answer for `item` under `ctx`, exactly as a filing would
/// get it (`check_evaluation_report_filing`), without writing anything. For
/// the Stop-time validator, which recomputes it on the log
/// truncated at the filing's own log position (`EventStore::truncated_copy`)
/// with the evaluation start as it stood there.
pub fn evaluation_filing_refusal(store: &EventStore, item: &Item, ctx: Option<&FilingContext>) -> Option<Refusal> {
    check_evaluation_report_filing(store, item, ctx)
}

/// What an agent text that carries one of THOR's two section headers is told
/// at the filing.
pub(super) fn typed_header_refusal() -> Refusal {
    Refusal {
        kind: Default::default(),
        problem: format!(
            "the text of this evaluation report carries a section header only THOR writes ('{}' or '{}')",
            gate::MACHINE_SECTION_MARK,
            gate::AGENT_SECTION_BEGIN
        ),
        fix: "take those lines out and send only your own TLDR and remarks: THOR writes the machine section above \
              them itself, from its log, when the report is filed"
            .to_string(),
    }
}

/// THE FILING OF AN EVALUATION REPORT. `Ok(None)` for a write that
/// is not one. For one that is: the filing gate
/// (`check_evaluation_report_filing`), and - when it passes - the item as it
/// is STORED: THOR's machine section for this evaluation
/// (`render_machine_section`, derived from the log up to its tip right now),
/// a blank line, `gate::AGENT_SECTION_BEGIN`, a newline, and the writer's own
/// text. `carried` is the machine block the report had before, for a revise
/// that files an existing report again: when the writer's text still opens
/// with it, only what follows it is the writer's own. A writer's text that
/// carries either header is refused - only THOR writes them.
pub(super) fn filed_evaluation_report(
    store: &EventStore,
    item: &Item,
    carried: Option<&str>,
    ctx: Option<&FilingContext>,
) -> Result<Option<Item>, Refusal> {
    if !gate::is_evaluation_report(item) {
        return Ok(None);
    }
    let own_text = match carried {
        Some(block) if item.text.starts_with(block) => &item.text[block.len()..],
        _ => item.text.as_str(),
    };
    if ctx.is_some() && gate::names_a_section_header(own_text) {
        return Err(typed_header_refusal());
    }
    if let Some(refusal) = check_evaluation_report_filing(store, item, ctx) {
        return Err(refusal);
    }
    let Some(ctx) = ctx else { return Ok(None) };
    let filed_seq = store.log_tip().map_err(|e| unreadable_log_refusal(&e))?;
    let machine = render_machine_section(store, &ctx.start, filed_seq);
    let mut filed = item.clone();
    filed.text = format!("{machine}\n\n{}\n{own_text}", gate::AGENT_SECTION_BEGIN);
    Ok(Some(filed))
}

// ------------------------------------------------ the machine section
//
// WHAT IT CLOSES. An evaluation report was whatever its session typed.
// Measured on a store copy: get showed "TLDR: evaluation of fxp. Nothing to
// add." and nothing else, and a revise could rewrite all of it. Now the first
// part of every filed report is written by THOR, from its event log alone:
// what was on the frozen lists, who judged what, how each rule settled, what
// was retracted or weakened in the window, and every write that came in
// through a side door.
//
// PURE, FROM THE LOG TRUNCATED AT F. `render_machine_section(store, start,
// filed_seq)` reads only events with seq <= `filed_seq` - the attester's
// recorded verifications written before it included - and never a live
// transcript, a file of the working copy or the clock. So the filing and the
// Stop-time validation render the same bytes, and a later event
// changes nothing about a section already written. `filed_seq` (F) is the
// log's tip when the filing was made; the report's own event comes after it.

/// The file a check reads, if it reads one.
pub fn check_file_of(check: &Check) -> Option<&str> {
    match check {
        Check::Contains { path, .. } | Check::Absent { path, .. } | Check::AbsentAll { path, .. } | Check::PathExists { path } => Some(path),
        _ => None,
    }
}

/// A check in a few plain words: its kind and the file it reads, if any.
pub fn check_in_words(check: &Check) -> String {
    let kind = serde_json::to_value(check)
        .ok()
        .and_then(|v| v.as_object().and_then(|o| o.keys().next().cloned()))
        .unwrap_or_else(|| "check".to_string());
    match check_file_of(check) {
        Some(path) => format!("{kind} {path}"),
        None => kind,
    }
}

/// A rule as `history` shows it at one step, in one line: its check, what it
/// is bound to and its severity - what a reader needs to tell what a change
/// took away. `None` for an item that can never fire.
pub fn rule_as_it_stood(item: &Item) -> Option<String> {
    if !item.kind.can_fire() {
        return None;
    }
    let check = item.check.as_ref().map_or("none".to_string(), check_named);
    let bound = item
        .bindings
        .iter()
        .map(|b| match b {
            Binding::Moment(action) => format!("moment {}", action.as_str()),
            Binding::Target { kind, value } => {
                let kind = serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                format!("{kind} '{}'", plain(value))
            }
            Binding::Always => "always".to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let bound = if bound.is_empty() { "nothing".to_string() } else { bound };
    Some(format!("check {}; bound to {bound}; severity {}", plain(&check), severity_name(item.severity)))
}

/// A check in full plain words: its kind, its literals and the file it
/// reads - "forbidden '--force'", "contains 'only-owner' in files/INGRESS.md".
/// A literal outside plain ASCII is named by its code point.
pub fn check_named(check: &Check) -> String {
    let lit = |l: &str| format!("'{}'", gate::shown_literal(l));
    let all = |ls: &[String]| ls.iter().map(|l| lit(l)).collect::<Vec<_>>().join(", ");
    match check {
        Check::PathExists { path } => format!("path_exists {path}"),
        Check::Contains { path, literal } => format!("contains {} in {path}", lit(literal)),
        Check::Absent { path, literal } => format!("absent {} in {path}", lit(literal)),
        Check::AbsentAll { path, literals } => format!("absent_all {} in {path}", all(literals)),
        Check::Forbidden { literals } => format!("forbidden {}", all(literals)),
        Check::Requires { when, required, exempt } if exempt.is_empty() => format!("requires {} on '{when}'", all(required)),
        Check::Requires { when, required, exempt } => {
            format!("requires {} on '{when}', except a call holding only {}", all(required), all(exempt))
        }
    }
}
