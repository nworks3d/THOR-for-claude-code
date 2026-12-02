use super::*;

pub(crate) fn render_note(id: &str, frozen: &Frozen, caps: &Caps) -> String {
    let mut out = nothing_to_do_line(frozen).map(|line| format!("{line}\n\n")).unwrap_or_default();
    out.push_str(&format!(
        "[THOR] The evaluation of '{}' started at log position {} ({}, {}; THOR's record '{id}'). The lists its report \
         is held to are fixed now: nothing that fires or is written later joins them.",
        frozen.project,
        frozen.started_seq,
        frozen.started_by,
        crate::time::iso8601_from_unix(frozen.started_unix)
    ));

    out.push_str("\n\n1. JUDGEMENT - ");
    if frozen.judgement.is_empty() {
        out.push_str("no item that fired in this session, or in another session of this project, owes a verdict, so the report is held to no judgement.");
    } else {
        // WHERE IT FIRED, under each item: the last distinct places
        // this session served it, frozen with the list. A long list shows one
        // place per item, so the note stays bounded.
        let per_item = if frozen.judgement.len() > model::store::FIRED_FULL_LIST_MAX { 1 } else { model::store::FIRED_TRIGGERS };
        let how_to_judge = if caps.compact {
            "Under each one is how often and where it fired last (mcp__thor__get(id: \"<id>\", fired: true) shows its recent \
             firings). For EACH one: first check it is still TRUE (revise it if the code says otherwise - a repair, not noise), \
             then mcp__thor__mark(id: \"<id>\") if it belonged where it fired, or mcp__thor__mark(id: \"<id>\", noise: true) \
             if not. Use the THOR tool itself - a verdict from a shell, a script or another session settles nothing:"
                .to_string()
        } else {
            format!(
                "Under each one is where it fired (here or in the other session; its last {per_item} distinct place(s); \
                 mcp__thor__get(id: \"<id>\", fired: true) shows its recent firings). Judge each one by whether it \
                 belonged THERE, with the THOR tool itself - a verdict from a shell, a script or another session settles \
                 nothing:"
            )
        };
        let basis = match caps.compact {
            true => format!("; {} more wait for the next evaluation", frozen.judgement_later),
            false => format!(
                " (a fact counts once per session; the most-served first, a quarter of what could be listed - at least {} \
                 and at most {} per evaluation - the ones this session saw fire ahead of the rest; {} more wait for the \
                 next evaluation)",
                model::store::EVALUATION_JUDGEMENT_LIST_MIN,
                model::store::EVALUATION_JUDGEMENT_LIST_MAX,
                frozen.judgement_later
            ),
        };
        out.push_str(&format!(
            "{} item(s) that fired in this session, or in another session of this project, and had fired in {}+ \
             sessions since their last verdict{basis}{ids}. {how_to_judge}",
            frozen.judgement.len(),
            model::store::JUDGEMENT_DEBT_AFTER,
            // The short form lists each id once, on its own line; only a cut list keeps the ids up here.
            ids = match caps.compact && caps.judgement >= frozen.judgement.len() {
                true => String::new(),
                false => format!(": {}", quoted(&frozen.judgement)),
            }
        ));
        for item in frozen.judgement.iter().take(caps.judgement) {
            if caps.compact {
                out.push_str(&format!("\n   - '{item}'{}", compact_fired_line(frozen.fired.get(item))));
                continue;
            }
            // CHECK TRUTH FIRST, on every line: field test 2 saw
            // ten verdicts given in five seconds with no look at whether the
            // items were still true; the advice stood once, above the list.
            out.push_str(&format!(
                "\n   - '{item}': first check it is still TRUE (revise it if the code says otherwise - a repair, not noise), \
                 then mcp__thor__mark(id: \"{item}\") if it belonged where it fired, or \
                 mcp__thor__mark(id: \"{item}\", noise: true) if not"
            ));
            out.push_str(&fired_line(frozen.fired.get(item), per_item));
        }
        if frozen.judgement.len() > caps.judgement {
            out.push_str(&more_line(frozen.judgement.len() - caps.judgement, id));
        }
        out.push_str(&format!(
            "\n   If you cannot judge one honestly, do not guess: add the tag '{}<id>:<reason>' to the report instead.",
            model::store::NOT_JUDGEABLE_TAG_PREFIX
        ));
    }

    // THE PINNED NOTES TO RE-READ: shown only when the evaluation
    // listed any. A re-read, never an unpin.
    if !frozen.reread.is_empty() {
        out.push_str(&format!(
            "\n\n1b. PINNED NOTES TO RE-READ - {} pinned note(s) (at most {} per evaluation, the ones re-read longest ago, \
             none within {} days of its last re-read): {}. A pinned note is the owner's standing choice, so it is RE-READ \
             here and never unpinned. {why}For each one: read it (mcp__thor__get(id: \"<id>\")), check it against the \
             code or the facts it is about, and do exactly ONE of two things with the THOR tool itself:",
            frozen.reread.len(),
            model::store::EVALUATION_REREAD_LIST,
            model::store::REREAD_MIN_DAYS,
            quoted(&frozen.reread),
            why = match caps.compact {
                true => "",
                false => "WHAT THIS MEANS: it is served at every session start, and nobody has looked at it for a while. ",
            }
        ));
        if caps.compact {
            // The ids stand in the list above; the two calls are said once.
            out.push_str(
                "\n   For EACH id: mcp__thor__mark(id: \"<id>\") if it is still right and still needed at every session \
                 start, or mcp__thor__revise(id: \"<id>\", text: \"<its text made right, or shorter>\")",
            );
        } else {
            for item in &frozen.reread {
                out.push_str(&format!(
                    "\n   - '{item}': mcp__thor__mark(id: \"{item}\") if it is still right and still needed at every session \
                     start, or mcp__thor__revise(id: \"{item}\", text: \"<its text made right, or shorter>\")"
                ));
            }
        }
        out.push_str(
            "\n   If you think one should not be pinned at all, say so in your report for the owner and leave it pinned: do \
             not unpin it, and do not mark it noise (that is refused). A tag, a reason or an unpin settles nothing. The \
             report is held until each one has a mark or a rewrite, and a mark or a revise of this turn counts once the \
             turn has ended.",
        );
    }

    out.push_str("\n\n2. TEETH - ");
    let machine = frozen.machine.as_ref().filter(|_| frozen.decided());
    match machine {
        None => out.push_str(&format!("{}.", model::store::STILL_DECIDING)),
        Some(machine) => {
            teeth_section(&mut out, id, frozen, machine, caps);
            disputes_section(&mut out, id, machine, caps);
            if let Some(signals) = machine.signals.as_ref().filter(|s| !s.sweep.is_empty()) {
                sweep_section(&mut out, id, signals, caps);
            }
            crowded_section(&mut out, id, frozen, caps);
            said_section(&mut out, frozen, caps);
        }
    }

    // WHAT NEEDS NO ACTION COMES LAST: the signals ask for a line in the
    // report and the open points for nothing, so a cut at the end of the note
    // never takes an item the session must act on.
    if let Some(signals) = machine.and_then(|machine| machine.signals.as_ref()) {
        signals_section(&mut out, id, signals, caps);
    }
    out.push_str("\n\n4. OPEN POINTS - ");
    open_points_section(&mut out, frozen, caps);
    out
}

/// Section 2 of the start note once the machine pass has finished: what THOR
/// decided itself, then the two lists that are the agent's, each item with
/// its reason and its exact call.
pub(crate) fn teeth_section(out: &mut String, record: &str, frozen: &Frozen, machine: &MachinePass, caps: &Caps) {
    let reached = machine.items.len();
    if reached == 0 && machine.not_reached == 0 {
        out.push_str("no rule of this project is owed a verdict from THOR's trial.");
        return;
    }
    // The rules tried include the ones that belong to no project: say so, so the
    // "of this project" count is not inflated by them.
    let tried = if machine.projectless == 0 {
        format!("{reached} old rule(s) of this project")
    } else {
        format!(
            "{} old rule(s) of this project and {} with no project ({reached} in all)",
            reached - machine.projectless.min(reached),
            machine.projectless
        )
    };
    // Only the outcomes that happened are named: the zero ones are the least
    // actionable words of the note.
    let outcomes: Vec<String> = [
        (machine.bites, "bite and are on the rule track now"),
        (machine.notes, "became a note"),
        (machine.pending_hung, "pending check(s) hung"),
        (machine.blocked, "held by a blocker only the owner can lift (see 4)"),
        (machine.needs_agent + machine.a4_only, "need you"),
        (machine.left_as_they_were(), "tried again and left as they were"),
    ]
    .iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    let outcomes = if outcomes.is_empty() { "nothing needed a change".to_string() } else { outcomes.join(", ") };
    out.push_str(&format!(
        "THOR tried {tried} itself at the start (time box {} s): {outcomes}; not reached this time: {}{}",
        machine.box_secs,
        machine.not_reached,
        match machine.not_reached {
            0 => ".".to_string(),
            n => format!(
                " - the time box ended before THOR reached {n} old rule(s); they are not owed in this evaluation and they \
                 lead the next start."
            ),
        }
    ));
    let hung: Vec<String> =
        machine.items.iter().filter(|i| i.outcome == MachineOutcome::PendingHung).map(|i| i.id.clone()).collect();
    if !hung.is_empty() {
        out.push_str(&format!("\n   pending checks hung: {}.", quoted(&hung)));
    }
    let line = |id: &String| {
        let item = machine.items.iter().find(|i| &i.id == id);
        let why = item.map(|i| i.detail.as_str()).unwrap_or("");
        let call = item.and_then(|i| i.call.clone()).unwrap_or_else(|| agent_call(id));
        format!("\n      - '{id}': {}. Call: {call}", why.trim_end_matches('.'))
    };
    let batch = frozen.batch();
    if batch.is_empty() {
        out.push_str("\n   a. THE BATCH - no rule needs a fix from you.");
    } else {
        out.push_str(&format!(
            "\n   a. THE BATCH - {} rule(s) that need a fix only you can make (at most {}): {}. Make the fix each \
             line names with the call shown; THOR tries the rule again and answers rule, note, or what is still \
             missing. An item is done when it answers rule or note. A tag, a reason or an open point settles nothing:",
            batch.len(),
            model::store::EVALUATION_TEETH_BATCH,
            quoted(batch)
        ));
        batch.iter().take(caps.batch).for_each(|id| out.push_str(&line(id)));
        if batch.len() > caps.batch {
            out.push_str(&more_line(batch.len() - caps.batch, record));
        }
        if frozen.batch_later > 0 {
            out.push_str(&format!(
                "\n      {} more rule(s) need the same and are not this evaluation's: a later one starts with them.",
                frozen.batch_later
            ));
        }
    }
    let a4_list = frozen.a4_list();
    if a4_list.is_empty() {
        out.push_str("\n   b. THE A4 LIST - no rule only lacks the naming of its check's literal.");
    } else {
        out.push_str(&format!(
            "\n   b. THE A4 LIST - {} rule(s) whose check bites and whose text only has to name the check's literal (at \
             most {}): {}. For each one, reword its text so it names the literal - nothing else has to change; the item \
             is done when THOR answers rule:",
            a4_list.len(),
            model::store::EVALUATION_A4_LIST,
            quoted(a4_list)
        ));
        a4_list.iter().take(caps.a4).for_each(|id| out.push_str(&line(id)));
        if a4_list.len() > caps.a4 {
            out.push_str(&more_line(a4_list.len() - caps.a4, record));
        }
        let later = machine.a4_only.saturating_sub(a4_list.len());
        if later > 0 {
            out.push_str(&format!("\n      {later} more rule(s) like these wait for the next evaluation."));
        }
    }
}

/// The exact call that hangs the real check on a disputed rule, in the shape
/// of its first dispute: a command tooth (legitimate_calls, accept_refusing)
/// becomes a forbidden check, a file span (may_change) a contains check. The
/// text is reworded in the same call because a check's literal has to be named
/// in the rule's own text.
pub(crate) fn hang_call(id: &str, first_argument: &str, files: &[String]) -> String {
    let check = match (first_argument, files) {
        ("may_change", [file]) => format!(
            "check_kind: \"contains\", check_path: {}, check_literal: \"<the subject>\"",
            model::store::ascii_json(file)
        ),
        ("may_change", _) => "check_kind: \"contains\", check_path: \"<the file the span is in>\", check_literal: \"<the subject>\"".to_string(),
        _ => "check_kind: \"forbidden\", check_literals: [\"<the subject>\"]".to_string(),
    };
    format!(
        "mcp__thor__revise(id: \"{id}\", text: \"<its text, reworded to name the subject>\", {check}, \
         because: \"<only if it drops a quoted form: why, {}+ chars>\")",
        model::store::DISPUTE_REASON_MIN_CHARS
    )
}

/// The exact call that confirms a dispute: the same rule, with the reason
/// restated. The span it names is the one the dispute names, and the reason
/// is asked for in the words of that kind of dispute.
pub(crate) fn confirm_call(id: &str, first_argument: &str, span: &str) -> String {
    let why = match first_argument {
        "may_change" => format!("why {span} may change"),
        "accept_refusing" => format!("why refusing {span} is the intent"),
        _ => format!("why {span} is legitimate"),
    };
    format!("mcp__thor__revise(id: \"{id}\", because: \"<{why}, {}+ chars>\")", model::store::DISPUTE_REASON_MIN_CHARS)
}

/// Item c of section 2 of the start note: the disputes the agent verifies
/// (`MachinePass::disputes`). Every line says what the item means, the exact
/// calls and when it is done - a signal without those makes an agent guess.
pub(crate) fn disputes_section(out: &mut String, record: &str, machine: &MachinePass, caps: &Caps) {
    let list = &machine.disputes;
    if list.is_empty() {
        out.push_str("\n   c. DISPUTES TO VERIFY - no rule stored by dispute since the previous evaluation waits to be verified.");
        return;
    }
    let ids: Vec<String> = list.iter().map(|d| d.id.clone()).collect();
    out.push_str(&format!(
        "\n   c. DISPUTES TO VERIFY - {} rule(s) stored by dispute (legitimate_calls, may_change or accept_refusing) since \
         the previous evaluation and not verified yet (at most {}): {}. WHAT THIS MEANS: the writer called the tooth THOR \
         built from the rule's words wrong, so the rule is a note that can never refuse anything (an audit on \
         2026-10-07 found 7 of 11 such disputes wrong). WHAT TO DO, per rule: open it (mcp__thor__get) and the file or \
         command it is about. If the disputed literal IS the rule's subject, or a better check exists: call 1 (hang \
         it). If it is only an incidental span: call 2 (confirm, with a reason naming what you read; \
         one shorter than {min} characters is refused). WHEN AN ITEM IS DONE: THOR accepted the call (rule or note for call 1, \
         'revised' for call 2). Retracting the rule with a reason also settles an item, only for a rule that is simply \
         wrong; a tag, a note or a line in the report settles nothing, and the report is held until every item is \
         done. EXAMPLE: 'the sensor delay is in microseconds' disputed on \
         'delay': its subject is 'microseconds', so call 1 with check_kind \"contains\", check_path \"sensor.cfg\", \
         check_literal \"microseconds\".",
        list.len(),
        model::store::EVALUATION_DISPUTE_LIST,
        quoted(&ids),
        min = model::store::DISPUTE_REASON_MIN_CHARS
    ));
    for dispute in list.iter().take(caps.disputes) {
        let first = dispute.arguments.first().map(|(name, _)| name.as_str()).unwrap_or("legitimate_calls");
        let span = dispute
            .arguments
            .first()
            .and_then(|(_, values)| values.first())
            .map(|v| format!("'{}'", cut_words(v, 36)))
            .unwrap_or_else(|| "the span".to_string());
        let because = match dispute.because.as_deref().map(|b| cut_words(b, 50)).filter(|b| !b.is_empty()) {
            Some(reason) => format!("writer's reason: '{reason}'"),
            None => "no reason recorded".to_string(),
        };
        out.push_str(&format!(
            "\n      - '{id}': {args}; {because}.\n         Call 1 (hang the check): {hang}\n         \
             Call 2 (confirm the dispute): {confirm}",
            id = dispute.id,
            args = model::store::dispute_in_words(&dispute.arguments),
            hang = hang_call(&dispute.id, first, &dispute.files),
            confirm = confirm_call(&dispute.id, first, &span),
        ));
    }
    if list.len() > caps.disputes {
        out.push_str(&more_line(list.len() - caps.disputes, record));
    }
    if !machine.disputes_later_ids.is_empty() {
        out.push_str(&format!(
            "\n      {} more dispute(s) wait for the next evaluation, which lists them first.",
            machine.disputes_later_ids.len()
        ));
    }
}

/// Item d of section 2 of the start note: the rules the false-block sweep
/// found refusing real calls that ran fine (`crate::sweep`). Only present when
/// there are some. Says what it means, the exact calls, when an item is done
/// and an example - a signal without those makes an agent guess.
pub(crate) fn sweep_section(out: &mut String, record: &str, signals: &model::store::SignalsSoFar, caps: &Caps) {
    let list = &signals.sweep;
    let ids: Vec<String> = list.iter().map(|h| h.rule.clone()).collect();
    out.push_str(&format!(
        "\n   d. FALSE-BLOCK SWEEP - {} item(s) would refuse or fire on real calls or replies of the last 30 days that ran \
         fine ({}): {}. WHAT THIS MEANS: THOR tried each rule on the calls it recorded; one that refuses what ran \
         fine is probably too wide, and the proxy in 3 cannot see it when the call was walked around. WHAT TO DO, per \
         item: read its example and the rule (mcp__thor__get). Fine call: narrow it with mcp__thor__revise(id: \"<id>\", \
         text: \"<reworded>\", check_kind: \"forbidden\", check_literals: [\"<narrower literal>\"], because: \"<why, \
         {}+ characters>\") or anchor it where it belongs (an answer entry: edit the response rulebook next to the \
         store). Right call: say so in the report, with the id. DONE WHEN: each item has one outcome in your report and \
         a narrowed rule answered rule or note. EXAMPLE: 'no-force-push' refused 'git push --force-with-lease' (ran \
         fine): narrow its literal to --force.",
        list.len() + signals.sweep_more,
        if signals.sweep_partial { "not all of the record is covered yet" } else { "all of the record covered" },
        quoted(&ids),
        model::store::DISPUTE_REASON_MIN_CHARS
    ));
    for hit in list.iter().take(caps.sweep) {
        let what = if hit.kind == "answer" { "fire on" } else { "refuse" };
        out.push_str(&format!(
            "\n      - '{}': would {what} {} of {} real, {} ran fine; e.g. {}",
            hit.rule, hit.refuses, hit.of, hit.ran_fine, hit.example
        ));
    }
    if list.len() > caps.sweep {
        out.push_str(&more_line(list.len() - caps.sweep, record));
    }
    if signals.sweep_more > 0 {
        out.push_str(&format!("\n      {} more are named by `serve sweep`, not here.", signals.sweep_more));
    }
}

/// Item e of section 2 of the start note: the crowded places of the project
/// (`Frozen::outranked`), each with the facts that sit on it. Only present when
/// there are some. Says what it means, the three exits, when an item is done
/// and an example - a signal without those makes an agent guess.
pub(crate) fn crowded_section(out: &mut String, record: &str, frozen: &Frozen, caps: &Caps) {
    let list = &frozen.outranked;
    if list.is_empty() {
        return;
    }
    let max = model::item::MAX_ITEMS;
    out.push_str(&format!(
        "\n   e. CROWDED PLACES - {} place(s) (at most {}) where more than {max} facts apply, so the lowest ranked are \
         outranked and never shown at their moment. WHAT THIS MEANS: a block shows {max} facts at most; a rule that \
         lost its place there is silent exactly when it was written for. WHAT TO DO, per place: read its facts \
         (mcp__thor__get) and do one of three things until it holds {max} or fewer: FOLD - mcp__thor__revise one fact \
         to carry another's point, then mcp__thor__retract the other with a reason naming the survivor; MOVE - \
         mcp__thor__revise one fact's bindings to the narrower file, command or host it is really about; RETRACT - \
         mcp__thor__retract one that is stale, with a reason. A fact with no check gives way before a rule whose check \
         can refuse; never clear a check that is true. A place where every fact is a heavier refusing rule is not \
         listed. DONE WHEN: the place holds {max} or fewer facts; a tag, a reason or a line in the report settles \
         nothing, and the report is held until every place is done. EXAMPLE: 'deploy.sh' holds 6 facts, two of them \
         say the same: revise one to carry both, retract the other, retract a stale third.",
        list.len(),
        model::store::EVALUATION_OUTRANKED_LIST,
    ));
    for place in list.iter().take(caps.crowded) {
        if place.always {
            // The session start block: its limit is bytes, not a count. The ids
            // are the pinned facts it cuts, so the note names a few of them.
            const NAMED: usize = 8;
            let shown = &place.occupants[..place.occupants.len().min(NAMED)];
            let rest = place.occupants.len() - shown.len();
            out.push_str(&format!(
                "\n      - '{}': {} pinned fact(s) do not fit in the {} bytes a session start carries and are cut from \
                 it, so they are never shown there: {}{}. Same three exits (fold, bind one to the command, file, tool \
                 or moment it is about and unpin it, retract a stale one); done when the block fits.",
                place.label(),
                place.occupants.len(),
                model::item::HOOK_OUTPUT_LIMIT_BYTES,
                quoted(shown),
                if rest > 0 { format!(" and {rest} more") } else { String::new() }
            ));
            continue;
        }
        out.push_str(&format!("\n      - '{}': {} facts, {}", place.label(), place.occupants.len(), quoted(&place.occupants)));
    }
    if list.len() > caps.crowded {
        out.push_str(&more_line(list.len() - caps.crowded, record));
    }
}

/// Item f of section 2 of the start note: what the owner typed since the
/// project's previous evaluation (`Frozen::said`). Only present when there is
/// a message. Says what it means, the exact command, what to store, when it is
/// done and an example - a signal without those makes an agent guess.
pub(crate) fn said_section(out: &mut String, frozen: &Frozen, caps: &Caps) {
    let Some(said) = frozen.said.as_ref().filter(|s| s.total > 0) else { return };
    let waiting = match said.waiting() {
        0 => String::new(),
        n => format!(
            "; the print holds the oldest {} and the {n} newer ones wait for the next evaluation (the next window starts \
             after the last message printed, so none is dropped)",
            said.shown
        ),
    };
    let unreadable = match said.unreadable {
        0 => String::new(),
        n => format!(" {n} transcript file(s) could not be read and are not on the list."),
    };
    out.push_str(&format!(
        "\n   f. WHAT WENT WRONG AND WHAT THE OWNER WANTS - {} message(s) the owner typed in this project since {} (short and \
         repeated ones left out, secrets blanked){waiting}.{unreadable} WHAT THIS MEANS: an owner who is new to this never \
         says \"this is a rule\"; they just talk, so the mistakes made and the wishes that should hold later are in these \
         messages, in whatever language, and THOR has no word list to find them with. WHAT TO DO: run `{}` (it prints the \
         list, oldest first, one line each with its date), read every line, then answer three questions. 1. Where did the \
         owner have to correct you, say something twice, or have something undone? Each of those is a mistake. 2. Which of \
         those mistakes would happen again in a new conversation if nothing is stored? For each one, look it up first \
         (mcp__thor__lookup), then store a rule (mcp__thor__remember) or correct the note that should have prevented it \
         (mcp__thor__revise): one fact per note, bound to the file, command or moment it is about, with a falsifier, never \
         a secret. 3. Did the owner say how he wants something done, also for later? Store that the same way. In your \
         report, write a line that starts with `MISTAKES:` and under it one line per mistake: what it was, and the id of \
         the rule that now prevents it, or one sentence on why it needs none (a one-off). With nothing found, write \
         `MISTAKES: none`. DONE WHEN: the print command has run in this session after the start and the line is in your \
         report; THOR checks both and refuses the report without them, but it cannot check the judgement itself.{example}",
        said.total,
        crate::said::date_of_ms(said.since_ms),
        said.command,
        // The example is the first thing the short form leaves out of this item.
        example = match caps.compact {
            true => "",
            false => {
                " EXAMPLE: the owner wrote \"I told you to ask before deleting\" after a file was removed: that is a \
                 mistake; store a rule bound to the delete command, falsifier \"the owner says deleting no longer needs \
                 asking\", and write \"MISTAKES:\" then \"- deleted a file without asking: rule ask-before-delete\"; \
                 \"ok go ahead with that\" is no mistake and no wish."
            }
        }
    ));
}

/// The start note's words about hook failures that were the machine going to
/// sleep or shut down (`model::store::HOST_WIDE_WORDS`): what it means, the one
/// thing to do (nothing), when it is done and an example. `alongside` is true
/// when real THOR failures are on the same line, so the paragraph only adds the
/// difference.
pub(crate) fn host_wide_words(count: usize, alongside: bool) -> String {
    let meaning = if alongside {
        format!(
            " The {count} marked \"{}\" are not launch failures: a hook of another program failed at the same moment with \
             the same exit code. WHAT TO DO FOR THOSE: nothing; leave them out of the numbers you tell the owner about. \
             DONE WHEN: they are not in your launch-failure count.",
            model::store::HOST_WIDE_WORDS
        )
    } else {
        format!(
            "\n      WHAT THIS MEANS: {count} hook(s) {}. A hook of another program failed at the same moment with the same \
             exit code, so Windows was suspending or shutting down and no hook could start; it is not a THOR fault. WHAT TO \
             DO: nothing - do not tell the owner it is a THOR problem and do not count it as a hook launch failure; you may \
             name the number in your report. DONE WHEN: there is nothing left to do. EXAMPLE: \"THOR health: 0 hook launch \
             failures; 3 hooks failed while the machine was going to sleep or shutting down - not THOR, nothing to do.\"",
            model::store::HOST_WIDE_WORDS
        )
    };
    meaning
}

/// Item c of the signals: the calls a rule let through because the owner himself asked for the
/// step, for his list. Silent when there are none.
pub(crate) fn owner_asked_part(out: &mut String, signals: &model::store::SignalsSoFar) {
    if signals.owner_asked.is_empty() {
        return;
    }
    out.push_str(&format!(
        "\n   c. LET THROUGH ON THE OWNER'S OWN WORDS since the previous report ({} call(s)), a list for the owner that only \
         this note holds: a rule refused each of these, the call was repeated with a whole message of the owner quoted, \
         THOR found that message among the last two he typed, and the call went through.",
        signals.owner_asked.len() + signals.owner_asked_more
    ));
    for line in &signals.owner_asked {
        out.push_str(&format!("\n      - {line}"));
    }
    if signals.owner_asked_more > 0 {
        out.push_str(&format!("\n      and {} older one(s) not listed here.", signals.owner_asked_more));
    }
    out.push_str(
        "\n      WHAT THIS MEANS: THOR checked that the quoted words were the owner's own, not that they asked for that \
         step. This list is how he sees it when his words were used for something he did not ask. WHAT TO DO: make no \
         tool call for this. Write one plain line per call in your summary for the owner: what was done, and on which \
         words of his; when his words do not clearly ask for what was done (a bare yes, a message about something \
         else), say so in that line and ask him to check it. DONE WHEN: your \
         report names every call listed here. EXAMPLE: \"A rule that keeps windows hidden let one call through on your \
         words 'open the report in a window': the report was opened in a window.\"",
    );
}

/// Section 3 of the start note: THOR's health and the refusal outcomes known
/// at the start (`MachinePass::signals`), so the agent can act on them before
/// it files. Each says what it means, the exact calls, when it is done and an
/// example, or says there is nothing to do.
pub(crate) fn signals_section(out: &mut String, record: &str, signals: &model::store::SignalsSoFar, caps: &Caps) {
    out.push_str(match caps.compact {
        true => {
            "\n\n3. SIGNALS BEFORE YOU FILE - two signals from THOR's log since the previous report that counts; the \
             machine section of your filing records them again for this evaluation's own window."
        }
        false => {
            "\n\n3. SIGNALS BEFORE YOU FILE - two signals THOR read from its log, from the previous report that counts up to \
             this start (refusals not yet verified at a Stop are not counted). The machine section of your filing records \
             them again for this evaluation's own window."
        }
    });
    out.push_str(&format!("\n   a. {}", signals.health));
    if signals.hook_failures == 0 && signals.skew_events == 0 && signals.host_wide_failures == 0 {
        out.push_str("\n      Nothing to do here.");
    } else if signals.hook_failures == 0 && signals.skew_events == 0 {
        out.push_str(&host_wide_words(signals.host_wide_failures, false));
    } else {
        out.push_str(
            "\n      WHAT THIS MEANS: a hook launch failure is a THOR hook (guard or Stop) that could not start, so nothing \
             from THOR reached that call; a version-skew event is a filing refused because its tool server was built from \
             another THOR than the checker (the report is on file but does not count). WHAT TO DO: put both numbers, the \
             hook events and the sessions in your report and tell the owner in your summary: after a skew, to restart \
             Claude (the next end-of-turn ask files a new report); after a launch failure, that the named hook needs his \
             attention (exit 66 with no output next to a sleep is the machine, not a broken hook). You cannot restart or \
             repair anything. DONE WHEN: the report holds them and the owner was told. EXAMPLE: \"THOR health: 1 hook \
             launch failure (PreToolUse, exit 126, session 0de7dc52, at 2026-10-06T04:18:30Z) - the owner should look at \
             that hook; 0 version-skew events.\"",
        );
        if signals.host_wide_failures > 0 {
            out.push_str(&host_wide_words(signals.host_wide_failures, true));
        }
    }
    out.push_str(&format!("\n   b. {}", signals.refusals));
    false_blocks_part(out, record, signals, caps);
    owner_asked_part(out, signals);
}

/// What item b of the signals says under its first line: the probable false blocks, each with
/// what to do, or that there is nothing to do.
pub(crate) fn false_blocks_part(out: &mut String, record: &str, signals: &model::store::SignalsSoFar, caps: &Caps) {
    if signals.false_blocks.is_empty() {
        out.push_str("\n      Nothing to do here.");
        return;
    }
    for block in signals.false_blocks.iter().take(caps.blocks) {
        if caps.compact {
            // The read call is the same for every rule: it is said once below.
            let restore = block.restore.replace(
                "because: \"<why the weakening was a mistake - at least 20 characters>\"",
                "because: \"<why>\"",
            );
            out.push_str(&format!("\n      - {}\n         restore: {restore}", block.line));
            continue;
        }
        out.push_str(&format!(
            "\n      - {}\n         Read: mcp__thor__history(id: \"{}\")\n         If the refusal was right, restore: {}",
            block.line, block.rule, block.restore
        ));
    }
    if signals.false_blocks.len() > caps.blocks {
        out.push_str(&more_line(signals.false_blocks.len() - caps.blocks, record));
    }
    if signals.false_blocks_more > 0 {
        out.push_str(&format!(
            "\n      {} more are not listed here (the {} above are the rules that refused the most calls); every one is listed \
             by running `{}` (the memory path is the one in your hooks). The machine section of your report names up to \
             {} again.",
            signals.false_blocks_more,
            signals.false_blocks.len().min(caps.blocks),
            model::store::doctor_full_command_for(None),
            model::store::FALSE_BLOCKS_LISTED
        ));
    }
    out.push_str(&format!(
        "\n      WHAT THIS MEANS: a refusal counts as a PROBABLE false block when someone other than THOR then retracted the \
         refusing rule or weakened it (cleared or changed its check, lowered its severity, dropped a binding) - a proxy, \
         not a verdict. WHAT TO DO, per rule: {read}, then decide from the refused call and the file or \
         command the rule is about whether it was legitimate. If it WAS, the weakening was right: write in the report \
         the rule id, the refused call and why. If it was NOT, put the rule back with the restore call under it and \
         your own reason of {}+ characters in because (a retracted rule comes back under a NEW id tagged with the old \
         one). If you cannot tell, say so and restore nothing. DONE WHEN: every rule listed has one of those outcomes \
         in your report, and a restore was answered rule or note.{example}",
        model::store::DISPUTE_REASON_MIN_CHARS,
        example = match caps.compact {
            true => "",
            false => {
                " EXAMPLE: 'no-force-push' refused 'git push --force-with-lease origin main', then its check was cleared: \
                 that call is safe, so the report says \"no-force-push refused git push --force-with-lease origin main, \
                 which is safe; clearing its check was right\"."
            }
        },
        read = match caps.compact {
            true => "read it (mcp__thor__history(id: \"<rule>\"))",
            false => "run its Read call",
        }
    ));
}

/// Section 4 of the start note: THOR's own open points (nothing for the
/// agent to do), then the legacy ones an agent filed earlier.
pub(crate) fn open_points_section(out: &mut String, frozen: &Frozen, caps: &Caps) {
    // THOR's own: as the machine pass left them once it has run; before
    // that, the ones that were open at the start.
    let (own, closed): (Vec<String>, Vec<(String, String)>) = match &frozen.machine {
        Some(machine) => (
            machine
                .points
                .iter()
                .map(|p| {
                    // The store-wide point says so: one for every project,
                    // never this project's own.
                    let store_wide = p.id == model::store::GLOBAL_RULES_POINT_ID;
                    let held = match (p.rules.len(), store_wide) {
                        (0, false) => format!("'{}'", p.id),
                        (0, true) => format!("'{}' (one point for the whole memory: the rules with no project)", p.id),
                        (n, false) => format!("'{}' (holds {n} rule(s): {})", p.id, named(&p.rules)),
                        (n, true) => format!(
                            "'{}' (one point for the whole memory: holds {n} rule(s) with no project: {})",
                            p.id,
                            named(&p.rules)
                        ),
                    };
                    match p.carried_by.is_empty() {
                        true => held,
                        false => format!("{held} - owner decides - {}", model::store::carriers_compact(&p.carried_by)),
                    }
                })
                .collect(),
            machine.points_closed.clone(),
        ),
        None => (
            frozen.open_points.iter().filter(|id| model::store::is_machine_point_id(id)).map(|id| format!("'{id}'")).collect(),
            Vec::new(),
        ),
    };
    let legacy: Vec<String> =
        frozen.open_points.iter().filter(|id| !model::store::is_machine_point_id(id)).cloned().collect();
    if own.is_empty() && closed.is_empty() && legacy.is_empty() {
        out.push_str("none.");
        return;
    }
    out.push_str("written and closed by THOR itself; none of them holds this report, and nothing here is for you to do.");
    if !own.is_empty() && caps.points {
        out.push_str(&format!(
            "\n   - THOR's own, open ({}): {}. Each says in its own text what clears it (`get` shows it) and closes \
             itself when its subject settles.",
            own.len(),
            own.join(", ")
        ));
    } else if !own.is_empty() {
        out.push_str(&format!(
            "\n   - THOR's own, open: {} of them, not listed here to keep this note short (`doctor` lists them).",
            own.len()
        ));
    }
    for (id, reason) in &closed {
        out.push_str(&format!("\n   - closed at this start: '{id}' ({reason})."));
    }
    if !legacy.is_empty() {
        out.push_str(&format!(
            "\n   - legacy ({}), filed by an agent before THOR wrote them itself: {}. They settle nothing and hold no \
             filing; doctor lists them for the owner. Retract one with a reason only when what it names is resolved.",
            legacy.len(),
            quoted(&legacy)
        ));
    }
}
