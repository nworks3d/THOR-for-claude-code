use super::*;

/// The Stop event: the end of a turn. Answers with a hold, a warning or nothing; every path ends in a `return`.
pub(crate) fn hook_stop(db_path: &Path, actor: &str, no_record: bool, copy: bool, payload: Value, session_id: String) -> Option<HookOutput> {
    // Surface 5, the Response Guard - handled FIRST and without opening the
    // store, because it watches the assistant's reply, not the memory. See
    // `serve::respond` for the whole story of why this surface had to be
    // rebuilt. Reads the assistant's last message straight from the payload
    // (Claude Code puts it there), and the owner's own last prompt from the
    // transcript `transcript_path` names (`last_user_prompt_from_payload` -
    // there is no payload field for that the way there is for the reply;
    // see that function's own doc comment), refuses to re-fire when a guard
    // already fired this turn (loop safety), and asks
    // `respond::guard_verdict` for BOTH tiers at once (SPEC-ENFORCEMENT.md
    // 1.1's three verdicts, `respond::GuardVerdict`) instead of the old
    // `respond::block_reason`, which could only ever see BLOCK. A BLOCK
    // reason returns immediately below, exactly as `block_reason` always did
    // - nothing after it in this function runs. A WARN reason (no block) is
    // instead held in `warn_text` rather than returned here: the ordering
    // guarantee this task exists to keep is that a WARN must never suppress
    // or delay Lane C's capture check or the stale-rule guard below, so it
    // only ever becomes visible (as `HookOutput::Warn`) at whichever point
    // below first finds nothing else to say - see `HookOutput::Warn`'s own
    // doc comment for the JSON shape this produces and exactly what is
    // proven versus assumed about it. Every error path (no rulebook,
    // unreadable rulebook, malformed JSON) yields neither tier - `warn_text`
    // stays `None` - and falls through the same way, either to Lane C's
    // capture check below (still on this Stop event) or, for every other
    // event name, past this whole block.
    // FIELD EVIDENCE, RECORDED ONCE (X3). Every refusal of this session
    // with no recorded verdict yet is checked against the session's own
    // transcript and the answer written to the log, at every Stop,
    // `stop_hook_active` or not: it never holds a turn, and transcripts
    // are deleted after about 30 days, so the answer has to be kept while
    // it can still be given. The main session's Stop also covers its
    // subagents' files (`serve::attest`'s reader walks them).
    // The same for every WRITE of this session through THOR's tool
    // server: verified against the transcript once every line
    // of the call is on disk, and recorded once - the only thing a
    // judgement-debt reader ever counts a verdict by.
    // AN EVALUATION WHOSE MACHINE PASS WAS CUT OFF: a start
    // record with no batch means the hook that started the evaluation
    // was killed between its two writes. This Stop finishes the pass and
    // writes the batch record before anything else, and the session is
    // shown the start note with what is now its to do (`resumed_note`
    // below). Never for a subagent's Stop: the evaluation is the main
    // session's.
    let mut resumed: Vec<model::store::EvaluationStart> = Vec::new();
    // THE UPKEEP BUDGET (`serve::stop_budget`): the steps below that only
    // catch the log up with things already done each ask it before they
    // start, and once it is spent they wait for the next Stop. The checks
    // that refuse or protect never ask.
    let budget = serve::stop_budget::StopBudget::for_session(db_path, &session_id);
    if !no_record {
        if let Ok(mut store) = serve::store_dir::open_existing(db_path) {
            if budget.allow(db_path, "refusal verifications", true) {
                serve::attest::record_refusal_verifications(&mut store, &session_id);
            }
            if budget.allow(db_path, "write verifications", true) {
                serve::attest::record_write_verifications(&mut store, &session_id);
            }
            if !payload_is_from_a_subagent(&payload) {
                // ANOTHER SESSION'S WRITES on this session's open
                // evaluation lists: checked here, so a filing
                // never waits on a session that went quiet.
                if budget.allow(db_path, "foreign write verifications", true) {
                    if let Err(error) = serve::attest::record_foreign_write_verifications(&mut store, &session_id) {
                        eprintln!("[THOR] another session's writes could not be checked: the log cannot be read ({error})");
                    }
                }
                // A hook Claude Code could not start leaves a record in
                // the transcript and nothing in THOR: written to the log
                // here, so the evaluation's machine section can say so.
                if budget.allow(db_path, "hook faults", true) {
                    let more = || budget.allow(db_path, "hook faults", true);
                    serve::attest::record_hook_faults_until(&mut store, &session_id, serve::claude_dirs::projects_dir().as_deref(), &more, &serve::hook_faults::machine_was_stopping_near);
                    // Failures an earlier scan of ANY session held back, now settled.
                    serve::attest::record_held_hook_faults(&mut store);
                }
                // The notes this session read with `get`: a useful mark on a pinned note
                // listed for a re-read counts only after one.
                if budget.allow(db_path, "note reads", true) {
                    let more = || budget.allow(db_path, "note reads", true);
                    serve::attest::record_note_reads_until(&mut store, &session_id, serve::claude_dirs::projects_dir().as_deref(), &more);
                }
                // THE READER OF A FILING: every evaluation
                // report on file whose filing has no validator record
                // yet is validated once - after the verifications above,
                // which it reads - and the answer recorded.
                if budget.allow(db_path, "report validation", true) {
                    serve::eval_filing::validate_new_reports(&mut store, serve::claude_dirs::projects_dir().as_deref(), &session_id);
                }
                if budget.allow(db_path, "evaluation resume", true) {
                    resumed = serve::eval_session::resume(&mut store, &session_id);
                }
            }
        }
        // The evaluation's old handover file is gone for good:
        // the start lives in the log now, and nothing reads the file.
        serve::eval_session::retire_handover_sidecar(db_path);
        // THE REAL-CALL CORPUS (`serve::corpus`): the tool calls this
        // session made since the last Stop, appended to a bounded sidecar
        // beside the store, so the standing sweep can try every rule
        // against what really happened. Read from the transcripts this
        // Stop already reads, only what is new, within a time box. A
        // subagent's Stop adds nothing: the main session's covers its
        // files.
        if !payload_is_from_a_subagent(&payload) && budget.allow(db_path, "real-call corpus", true) {
            let named = payload.get("transcript_path").and_then(|v| v.as_str()).map(Path::new);
            let at = payload.get("cwd").and_then(|v| v.as_str()).map(Path::new);
            let fallback = project::session_project(db_path, &session_id, at);
            serve::corpus::record_session(
                db_path,
                &session_id,
                named,
                serve::claude_dirs::projects_dir().as_deref(),
                fallback.as_deref(),
                time::now_unix(),
            );
        }
    }
    let transcript = StopTranscript::of(&payload);
    let already_fired = payload.get("stop_hook_active").and_then(|v| v.as_bool()).unwrap_or(false);
    // What the session is told when this Stop finished a cut-off pass.
    // It never replaces the Response Guard below - an early return here
    // would blind it for this Stop, the mistake this arm has made twice
    // before. It RIDES WITH the guard's own verdict instead: appended to
    // its block or its warning, and a block of its own only once the
    // guard had none.
    let resumed_note: Option<String> = (!resumed.is_empty())
        .then(|| resumed.iter().map(serve::eval_session::resumed_note).collect::<Vec<_>>().join("\n\n"));
    let with_resumed = |text: String| match &resumed_note {
        Some(note) => format!("{text}\n\n{note}"),
        None => text,
    };
    let msg = payload.get("last_assistant_message").and_then(|v| v.as_str()).unwrap_or("");
    // The Response Guard's rulebook judges the SHAPE of a reply (length,
    // a summary first, evidence for a claim) for the OWNER's own
    // reading. An agent's reply is read and judged by the main session,
    // not by him, so a rule of that KIND should not reach it - but two of
    // the rulebook's own rules are not about how a reply reads, they are
    // about whether the agent told the truth (a claim of having checked
    // something with no evidence, a claim that something could not be
    // reached without trying), and those must keep catching a subagent
    // exactly as they catch the owner's own main session: a subagent
    // that lies about either is the same lazy-agent behaviour this whole
    // project exists to catch, regardless of who reads the lie. So the
    // call into `respond::guard_verdict` is never skipped for a
    // subagent: `is_subagent` is PASSED INTO it instead, and each rule in
    // the rulebook carries its own optional `owner_reading_only` field
    // deciding whether THAT rule is exempt for a subagent payload - see
    // `respond/verdict.rs`'s own "READER SCOPE" doc comment, right above
    // `evaluate_opt_in`, for the field, its default, and the
    // measurement (15 of 25 real agent reports refused on style rules
    // alone, zero on the honesty rules) that decided it.
    //
    // Computed once, here, and read by both verdict computations below
    // (the `already_fired` retry pass and the ordinary first pass), each
    // passing it into its OWN call into `respond::guard_verdict` rather
    // than sharing one early return - this project has measured twice
    // what a single early return across several gates does to the ones
    // after it (the rule about a loop guard blinding a whole hook). Every
    // debt below (`setup_debt`, Lane C's `capture_stop_check`,
    // `crowding_debt`, `judgement_debt`, `stale_guard_stop_check`) and
    // the backlog burn (`teeth_debt`) reuses this same value but decides
    // its own subagent scope independently, at its own call site.
    let is_subagent = payload_is_from_a_subagent(&payload);
    // Who READS this answer, which is a different question from who
    // wrote it: an agent's answer is normally read by the session that
    // spawned it, but a caller can say the owner reads it himself
    // (`payload_says_the_owner_reads_the_answer`). Only the Response
    // Guard's reader-scoped rules read this; every debt below keeps
    // reading `is_subagent`, so the agent's own session separation holds.
    let reader_is_an_agent = is_subagent && !payload_says_the_owner_reads_the_answer(&payload);
    // A `path:line` citation, a line number next to a file name, or a
    // commit in the answer counts as evidence only when it is real: a line
    // under the session's own working directory, a commit in its git
    // repository - and only when the payload names a working directory
    // that exists; without it the Response Guard judges all of them by
    // their shape, as before. See `respond`'s own "checked evidence"
    // section, `cited_line_exists` and `real_commits`.
    let payload_cwd = payload.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from);
    let evidence_root: Option<PathBuf> = payload_cwd.as_deref().and_then(|cwd| cwd.canonicalize().ok());
    let look_up_citation =
        |cited: &str, line: u64| evidence_root.as_deref().is_some_and(|root| serve::evidence::cited_line_exists(root, cited, line));
    // git is handed the working directory as the payload names it, never
    // the canonical form: on Windows that is a `\\?\` path, which is not
    // one every git build reads.
    let look_up_commits = |candidates: &[String]| payload_cwd.as_deref().and_then(|cwd| serve::evidence::real_commits(cwd, candidates));
    let evidence_lookup =
        respond::EvidenceLookup { line_exists: &look_up_citation, real_commits: &look_up_commits };
    let citation_lookup: Option<&respond::EvidenceLookup> =
        if evidence_root.is_some() { Some(&evidence_lookup) } else { None };
    // Why: "my
    // TLDR rules worked an hour ago and now they are gone."
    //
    // `stop_hook_active` means a Stop hook already held this turn once.
    // Returning None on it was loop safety, and it was too wide: it
    // switched off the Response Guard as well as the debts. That went
    // unnoticed while blocks were rare. The moment one debt started
    // firing every turn, EVERY follow-up reply landed in an already-fired
    // turn, and the guard silently stopped watching any of them - exactly
    // the replies most likely to need it, since they come after a nudge.
    //
    // So the second pass still reads the reply and still says what it
    // found, as a WARN. A warning cannot hold the turn, so it cannot
    // loop; the loop safety that matters is keeping BLOCK to one pass,
    // not going blind. Only the EMPTY-message case is an early-out here
    // any more (`is_subagent` is no longer folded into it - see this
    // arm's own `is_subagent` doc comment above for why): a subagent
    // payload still reaches `respond::guard_verdict` below, exactly like
    // the owner's own main session, and it is `guard_verdict` itself
    // that decides, rule by rule, whether `is_subagent` excuses this
    // particular fire.
    if already_fired {
        // The retry Stop of a held turn never holds the tidy step again, but it
        // still records this conversation's stake (the proposal may have been
        // shown in the very turn that was held) and may settle the step.
        if !is_subagent && !copy && !no_record && !session_kind(&payload).headless {
            let _ = order_debt(db_path, &payload, &session_id, no_record);
        }
        // A Stop that already held this turn once may not hold it again
        // (loop safety): a resumed note still arrives, as a warning.
        // ONE EXCEPTION: the evaluation this session owes. Field
        // case both sessions did their evaluation work inside
        // the turn the ask held, ended it to "file next turn", and this
        // branch let both go silently - no next turn ever came. So while
        // this session's evaluation is open and unfiled (or was just
        // voided and is still due), this Stop holds again - but only after
        // the session did something since the last hold, and at most
        // `REHOLD_MAX` times in one turn, so it can never loop.
        let guard_text = (!msg.trim().is_empty()).then(|| {
            let rulebook_text = respond::rulebook_with_language(
                std::fs::read_to_string(respond::default_rulebook_path(db_path)).ok(),
                serve::plan::reply_language(db_path).as_deref(),
            );
            let (last_prompt, commands) = transcript.turn_view();
            let verdict = respond::guard_verdict_in_turn(
                rulebook_text.as_deref(),
                msg,
                &last_prompt,
                reader_is_an_agent,
                citation_lookup,
                &commands,
            );
            record_reply_in_corpus(db_path, &payload, &session_id, msg, &last_prompt, &commands, &verdict, no_record);
            say_breach_at_next_prompt(db_path, &session_id, &verdict, is_subagent, no_record);
            verdict.block_reason.or(verdict.warn_reason)
        });
        let guard_text = guard_text.flatten();
        // THE LEASE GOES BACK WHEN THE DEBT IS PAID. The retry
        // Stop that follows a paid debt returns here and never reaches the
        // release at the end of the first-pass arm: field case
        // a session kept the project's lease 34 minutes after it had
        // paid, and any other session owing there was told "held
        // elsewhere" for as long.
        if !is_subagent && !no_record {
            release_lease_when_paid(db_path, &session_id);
        }
        let owed = match (is_subagent, copy) {
            (true, _) => None,
            // A copy's own filing: handed the call that sends its proof as
            // soon as the transcript shows it, held again (a few times)
            // while it is not.
            (false, true) => {
                let cwd = payload.get("cwd").and_then(|v| v.as_str()).map(Path::new);
                let at = project::session_project(db_path, &session_id, cwd);
                match copy_eval_stop(db_path, &session_id, at.as_deref(), false) {
                    EvalStop::Ask(text) => Some(Rehold::Hold(text)),
                    EvalStop::Elsewhere(line) => Some(Rehold::Say(line)),
                    EvalStop::Quiet => None,
                }
            }
            (false, false) if no_record => None,
            (false, false) => evaluation_after_a_hold(db_path, &session_id, &payload),
        };
        match owed {
            Some(Rehold::Hold(reason)) => {
                let parts: Vec<String> = resumed_note.clone().into_iter().chain(guard_text.clone()).chain(std::iter::once(reason)).collect();
                return Some(HookOutput::block(parts.join("\n\n")));
            }
            Some(Rehold::Say(line)) => {
                let parts: Vec<String> = resumed_note.clone().into_iter().chain(guard_text.clone()).chain(std::iter::once(line)).collect();
                return Some(HookOutput::Warn { text: parts.join("\n\n") });
            }
            None => {}
        }
        let text = match guard_text {
            Some(text) => with_resumed(text),
            None => resumed_note?,
        };
        return Some(HookOutput::Warn { text });
    }
    // A first-pass Stop of a main session: where the log stands, so a
    // later Stop in this same turn can tell whether the session did
    // anything since (`evaluation_after_a_hold`).
    if !is_subagent && !no_record {
        record_turn_mark(db_path, &session_id);
    }
    // Where this Stop stands, resolved once, BEFORE any verdict below can
    // return: the folder, and the project the session is counted in.
    let stop_root: Option<PathBuf> =
        payload.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from).or_else(|| std::env::current_dir().ok());
    // A working directory that belongs to no project falls back to the
    // project this session last worked in (`project::session_project`,
    // the same answer the work clock and the hard guards use) - otherwise
    // a `cd` into a scratch folder silences every debt the session still
    // owes there.
    let stop_project = project::session_project(db_path, &session_id, stop_root.as_deref());
    // EVERY FIRST-PASS STOP IS COUNTED, whoever holds
    // it: a Stop the Response Guard (or any debt below) holds is still a
    // Stop of this session, and the first-Stop gate reads this
    // count. It must not be taken only when nothing earlier had returned,
    // so a session whose replies the guard always held was never counted
    // and never reached its second Stop. A subagent's Stop is work of its
    // session, never a Stop that counts or can be held.
    let stop_now = time::now_unix();
    if is_subagent {
        usefulness::record_hook_event(db_path, stop_project.as_deref(), &session_id, true, stop_now);
    } else {
        usefulness::record_main_stop(db_path, stop_project.as_deref(), &session_id, stop_now);
    }
    // FORMAT DRIFT: this session's transcript is in a shape THOR
    // cannot read. Then no report can be checked or counted, so the
    // evaluation is not asked for - it could not be filed - and every
    // turn says so instead, riding with whatever else this Stop says.
    let drift_note: Option<&str> = (!is_subagent && stop_project.is_some() && !no_record)
        .then(|| serve::eval_filing::session_drifted(db_path, serve::claude_dirs::projects_dir().as_deref(), &session_id))
        .filter(|drifted| *drifted)
        .map(|_| serve::eval_filing::DRIFT_LINE);
    // Same shape for the ordinary first pass: only an empty message
    // skips the call into `respond::guard_verdict` now. A subagent
    // payload still computes a real verdict - `warn_text` (and the BLOCK
    // returned just below, from `verdict.block_reason`) can still carry
    // whichever rules `owner_reading_only` did NOT excuse for this
    // payload, the same as the owner's own main session would see for
    // those same rules.
    let warn_text: Option<String> = if msg.trim().is_empty() {
        None
    } else {
        let rulebook_text = respond::rulebook_with_language(
            std::fs::read_to_string(respond::default_rulebook_path(db_path)).ok(),
            serve::plan::reply_language(db_path).as_deref(),
        );
        let (last_prompt, commands) = transcript.turn_view();
        let verdict = respond::guard_verdict_in_turn(
            rulebook_text.as_deref(),
            msg,
            &last_prompt,
            reader_is_an_agent,
            citation_lookup,
            &commands,
        );
        record_reply_in_corpus(db_path, &payload, &session_id, msg, &last_prompt, &commands, &verdict, no_record);
        say_breach_at_next_prompt(db_path, &session_id, &verdict, is_subagent, no_record);
        if let Some(reason) = verdict.block_reason {
            // THE GUARD NEVER STARVES THE EVALUATION ASK (
            // NEW-1). The guard's block holds this turn once and the
            // retry cannot hold it again, so an ask that waited for a
            // Stop the guard let through would never come to a session
            // whose replies are always too long or lack a summary. The
            // ask - with the start note of the evaluation it starts -
            // rides with the guard's block instead, the way a resumed
            // machine pass's note does: the guard is never
            // skipped, and neither is the ask.
            let text = match is_subagent {
                true => reason,
                false => with_eval_ask(db_path, &session_id, stop_root.as_deref(), stop_project.as_deref(), drift_note, no_record, reason),
            };
            return Some(HookOutput::block(with_resumed(text)));
        }
        let ignored = ignored_rules_notice(db_path, &session_id, no_record).map(|notice| {
            if !is_subagent {
                serve::next_turn::queue(db_path, &session_id, &notice.for_the_assistant);
            }
            notice.for_the_person
        });
        match (verdict.warn_reason, ignored) {
            (Some(warning), Some(line)) => Some(format!("{warning}\n\n{line}")),
            (warning, line) => warning.or(line),
        }
    };
    // The Response Guard had no block: a finished machine pass holds this
    // Stop once, with the start note (and the guard's warning, if any).
    if let Some(note) = resumed_note {
        let reason = match warn_text {
            Some(warning) => format!("{note}\n\n{warning}"),
            None => note,
        };
        return Some(HookOutput::block(reason));
    }

    // A MEMORY FILE THAT CANNOT BE WRITTEN (read-only file or folder, full disk)
    // releases every hold below: each of them can only be settled by a write, so
    // holding the turn would never end. One plain line says why; the holds come
    // back by themselves once the file can be written again.
    if !is_subagent && !copy && !no_record && serve::store_dir::cannot_be_written(db_path) {
        let line = serve::person_line::line(serve::person_line::Hold::StoreUnwritable, serve::plan::reply_language(db_path).as_deref());
        let text = match warn_text {
            Some(warning) => format!("{line}\n\n{warning}"),
            None => line.to_string(),
        };
        return Some(HookOutput::Warn { text });
    }

    // Lane C, C2 (SPEC-ENFORCEMENT.md 2.2) - the Response Guard above had
    // no BLOCK to return (a WARN, if any, is only pending in `warn_text`
    // so far, not yet returned), so this is still the one Stop path that
    // may open the store, and only read-only. See `capture_stop_check`'s
    // own doc comment.
    //
    // THE FOURTH DEBT (`setup_debt`) and Lane C's C2 (`capture_stop_check`)
    // share this one `!is_subagent` check: both are about who is on the
    // other end of the conversation, not about the store's own state.
    // Lane C never blocks a subagent's Stop over a "decision" that lives
    // only in its own delegated task prompt
    // (`payload_is_from_a_subagent`'s own doc comment) - the prompt was
    // written by an orchestrating agent, not the owner, so there is no
    // decision of HIS to attribute. `setup_debt` never walks a subagent
    // through AGENTS.md's setup questions - there is no owner in the
    // room to walk through anything (see `setup_debt`'s own doc
    // comment). A per-gate check, not the wider, shared early return
    // this arm once had - the shape that also swallowed the Response
    // Guard's own subagent behaviour (see the rule about a loop guard
    // blinding a whole hook, and `is_subagent`'s own doc comment above).
    // THE EVALUATION ASK RIDES WITH THESE BLOCKS TOO, as it
    // rides with the Response Guard's: setup, the capture check and the
    // crowding question below each hold the turn once, and an ask that
    // waited for a Stop none of them held could wait for good. The block
    // is never skipped; the ask, when this session owes it, follows its
    // reason in the same block, and the Stop was counted once above.
    let hold = |reason: String| {
        let text =
            with_eval_ask(db_path, &session_id, stop_root.as_deref(), stop_project.as_deref(), drift_note, no_record, reason);
        Some(HookOutput::block(text))
    };
    // COPY MODE: every debt below is settled by a write to the log (a `remember`,
    // `revise`, `retract` or `mark`), which this machine can only queue. Holding the
    // turn for one would repeat until the next pull, so a copy asks for none.
    let mut order_say: Option<String> = None;
    if !is_subagent && !copy {
        if let Some(reason) = serve::store_dir::open_existing(db_path).ok().and_then(|s| setup_debt(&s)) {
            return hold(reason);
        }

        // THE LAST SETUP STEP: offering to put earlier work in order.
        // Never in a headless session (no person to ask), never before the
        // first-session setup note is retracted.
        if !session_kind(&payload).headless {
            match order_debt(db_path, &payload, &session_id, no_record) {
                Some(OrderStop::Hold(reason)) => return hold(reason),
                Some(OrderStop::Say { owner }) => order_say = Some(owner),
                None => {}
            }
        }

        if let Some(reason) = capture_stop_check(db_path, &session_id) {
            return hold(reason);
        }
    }

    // THE MESS YOU MADE THIS SESSION, before the older debt below it.
    // Asked first because it is the only one whose answer decays: the
    // person who wrote the fact still knows what it was for, and tomorrow
    // nobody does.
    // The project THIS session is working in, from the payload's own cwd
    // (`stop_project`, resolved at the top of this arm, before the
    // Response Guard, because the shared `session_project` below is
    // computed after this early Stop branch returns). It routes the
    // crowding nag to the session whose project the fact belongs to (see
    // crowding_debt). (`teeth_debt` no longer takes
    // the folder: it reads `model::store::settlement`, which
    // judges a rule against its project's REGISTERED working copy, never
    // the folder a Stop ran in.)
    // GATED ON `is_subagent`: a fact landing on an already-full anchor is
    // still true of the STORE no matter who wrote it, but PAYING this
    // debt (fold or re-anchor with `revise`, retract, or the
    // `crowded-on-purpose` tag) is a write through the tool server,
    // which stamps every write it makes - a subagent's included - with
    // the same session identity the owner's own main session would
    // carry (see this function's own watermark note on the shared
    // constant `"mcp"`), so nothing in the store afterward would show
    // that a delegate resolved it rather than him. A false record like
    // that is worse than the gap silence leaves, and the owner will
    // never see this maintenance question either way, so holding a
    // subagent's turn for it spends a whole agent run on nothing he
    // asked for. Agents among themselves are not held by this; it
    // applies only to what is addressed to him.
    if !is_subagent && !copy {
        if let Some(reason) = serve::store_dir::open_existing(db_path)
            .ok()
            .and_then(|s| crowding_debt_within(&s, db_path, &session_id, stop_project.as_deref(), &budget))
        {
            return hold(reason);
        }
    }

    // SCRIPT FILES LEFT OUTSIDE ANY GIT REPOSITORY (`serve::leftover_scripts`),
    // only when the owner named a tools folder: once per file per session,
    // for a file still there and untouched for 30 minutes. Like the debts
    // above it is about this session's own doing, so it is never asked of
    // a subagent; a copy takes no state write, so it could not remember
    // having asked and asks nothing.
    if !is_subagent && !copy && budget.allow(db_path, "leftover scripts", true) {
        if let Some(reason) = serve::leftover_scripts::hold_reason(db_path, &session_id, time::now_unix()) {
            return hold(reason);
        }
    }

    // A CONVERSATION IN A FOLDER OF NO PROJECT (the app's temporary place), at its
    // first turn end (a plain question too) and never moved: held ONCE per session, so the person is asked
    // to move it to a project folder (`serve::other_project`). Never for a
    // subagent, a copy or a session that records nothing, and the transcript is
    // read only when the folder belongs to no project.
    if !is_subagent && !copy && !no_record {
        if let Some(reason) = no_project_stop_hold(db_path, &payload, &transcript, &session_id, stop_root.as_deref(), stop_project.as_deref()) {
            return hold(reason);
        }
    }

    // A RULE BROKEN THIS TURN BY A ROUTE NO TOOL GUARD SAW (a script that
    // edited a guarded file): `serve::turn_violation`. Held like the debts
    // above, so the evaluation ask rides with it. The ids it covers are kept
    // away from the stale-rule guard below: a check that held and now fails
    // is a violation, never staleness.
    let mut turn_say: Option<String> = None;
    let mut turn_covered: std::collections::HashSet<String> = std::collections::HashSet::new();
    if !is_subagent && !copy && !no_record {
        let found = turn_violation_stop_check(db_path, &session_id, actor, stop_root.as_deref(), stop_project.as_deref());
        if let Some(reason) = found.hold {
            return hold(reason);
        }
        turn_say = found.say;
        turn_covered = found.covered;
    }

    // THE EVALUATION DEBT (asked ahead of the judgement debt
    // below; see `usefulness`'s own
    // "evaluation debt" section for how it is decided). Everything below
    // this asks about ONE item at a time - the busiest owed one,
    // batched, still one item's own verdict per `mark` call. This asks a
    // different question: does NO evaluation report for this project
    // still COVER it (a report covers the next `usefulness::
    // EVAL_REPORT_COVERS_HOURS` hours from the Stop that first saw it -
    // `usefulness::eval_report_covers`), and has THIS session already
    // accrued enough work here (`usefulness::EVAL_FIRST_WORK_MINUTES`,
    // or `usefulness::EVAL_REPEAT_WORK_MINUTES` once a covering report
    // already exists - `usefulness::eval_debt_owed`) for the honest
    // answer to be the WHOLE end-of-session routine (`ops::install::
    // seed_eval_command`'s file, `/thor-eval`) rather than one more
    // item. `stop_project` (resolved above, shared with `crowding_debt`/
    // `judgement_debt` below) is reused for the identical reason: this
    // checkout's own project, never a backlog that belongs to a
    // different one.
    //
    // THE ACCRUAL ITSELF (`usefulness::record_hook_event`) RUNS UNCONDITIONALLY FOR EVERY STOP OF A
    // CHECKOUT THAT RESOLVES TO A PROJECT, subagent included - a
    // subagent's own Stop still counts as work of ITS session (see that
    // function's own doc comment), it simply can never be the Stop that
    // BLOCKS, exactly like every other debt here. This is the store-free
    // half: it reads and writes only the small sidecar beside the store,
    // never the store itself, so it costs nothing close to what
    // `update_eval_debt_state` below does.
    //
    // ASKED BEFORE `judgement_debt` BELOW, ON PURPOSE,
    // an evaluation settles the judgement debt anyway - it is the same
    // backlog, judged in bulk instead of one item at a time - so asking
    // for one more single item first would waste the very turn that was
    // about to settle the whole backlog.
    //
    // THE SIDECAR'S REPORT-DETECTION HALF (`usefulness::update_eval_
    // debt_state`, which DOES open the store) RUNS UNCONDITIONALLY HERE
    // TOO, before the gate below, FOR EVERY CHECKOUT THAT RESOLVES TO A
    // PROJECT - but only for a MAIN session (`!is_subagent`, unlike the
    // accrual above): it is how this project's own facts (how long ago
    // THOR started tracking it, and whether an evaluation report has
    // been seen for it) stay true on every main-session Stop inside that
    // project, regardless of whether this particular turn ends up
    // blocked - a turn that is never blocked must still leave the
    // record exactly as accurate as one that was. Run BEFORE the
    // accrual's own call so a report this very Stop first notices can
    // reset THIS session's own accrual immediately, in the same turn,
    // rather than waiting for a later event to notice the sidecar
    // changed underneath it. NEVER RUN AT ALL WHEN `stop_project` IS
    // `None` - see the `stop_project.is_some()` paragraph below for why.
    //
    // THE DEBT IS NOT GATED ONCE PER SESSION: the owner does not want to ever have to run an
    // evaluation himself, and a debt that could be waited out once per session was not enough.
    // The stop decision reads the accrual `record_hook_event` just computed rather than
    // measuring anything itself, and BLOCKS THE FIRST STOP OF EVERY TURN for as long as it
    // holds - the "once per turn, not once per session" loop safety this
    // needs is the SAME `stop_hook_active` handling already at the very
    // top of this `Stop` arm (the `already_fired` branch above), not a
    // second copy of it: a retried Stop within the SAME turn never
    // reaches this far down at all. `usefulness::record_eval_debt_asked`
    // below, on the other hand, DOES run again on every fresh turn the
    // debt fires for - it is not a once-only marker, it is a running
    // count of how many times this project has now been asked since its
    // last report.
    //
    // THE BLOCKING CHECK ITSELF STAYS GATED ON `is_subagent`,
    // independently, at its own call site, same as every debt here: a
    // subagent cannot itself type `/thor-eval` - there is no owner in
    // the room for that any more than there is for `setup_debt`'s own
    // conversation - so holding its turn over a routine only the owner
    // can run would spend a whole agent run asking for something it
    // cannot do. The report-detection sidecar update is skipped for a
    // subagent too - see `update_eval_debt_state`'s own doc comment on
    // why "every main-session Stop" excludes it - though the accrual
    // above is NOT: see that paragraph above for why the two differ.
    //
    // ALSO GATED ON `stop_project.is_some()`, at this same call site,
    // silencing this debt for good needs a live Report
    // tagged `evaluation-report`, and `model::gate`'s ground 21
    // (`NO_SCOPE_PROBLEM`) refuses to declare a Report - or any other
    // archive-kind item - with no project at all (see that constant's
    // own doc comment for the refusal text). A checkout that resolves to
    // no project could otherwise be asked forever, with no honest way to
    // ever silence it - exactly the trap this half of the gate exists to
    // close. Both the accrual and the report-detection update are
    // skipped for the identical reason, not only the ask itself: growing
    // either half of the sidecar under the empty-project key
    // (`usefulness::project_key`) for a checkout that can never file the
    // report that would read it back would only grow state nothing can
    // ever act on. A "" entry already sitting in a sidecar written
    // before this gate existed is left exactly as it is - inert from
    // here on, never read for a no-project checkout any more, and never
    // deleted either. `evaluation_debt` below carries the identical
    // guard a second time, on purpose (see its own doc comment), so the
    // rule still holds even if a future caller reaches it some other
    // way.
    // The clock is the PROJECT's, and
    // the ask follows the work - every project this session worked in
    // since that project's newest valid evaluation, the folder's own
    // first - but lands only on a session with ten minutes of its own
    // work there, never at its first Stop there, and not while another
    // session runs that project's evaluation (while that session was
    // active within the last 30 minutes, `EVALUATION_IDLE_MINUTES`). See
    // `eval_stop_ask` and `usefulness::stop_decision`. A subagent's Stop
    // still counts as work of its session, never as a Stop that can be
    // held. What the paragraphs above say about `stop_project.is_some()`
    // now holds per project: the facts are refreshed, and the ask made,
    // for every project this session worked in - from a folder of no
    // project too - while the no-project key itself is still never
    // written.
    // The Stop itself was counted above, before the Response Guard
    let mut elsewhere_note: Option<String> = None;
    // NEVER CUT BY THE UPKEEP BUDGET: an open evaluation is promised again at the next turn's
    // first Stop (`evaluation_after_a_hold`), and a Stop whose verification steps spent the
    // 5 seconds would otherwise skip the ask and break that promise. A fresh start is already
    // handed to `serve::eval_worker`, so the ask itself is quick.
    if !is_subagent {
        match stop_eval_decision(db_path, &session_id, stop_root.as_deref(), stop_project.as_deref(), drift_note.is_none(), no_record) {
            EvalStop::Ask(reason) => {
                return Some(HookOutput::block(reason));
            }
            EvalStop::Elsewhere(line) => elsewhere_note = Some(line),
            EvalStop::Quiet => {}
        }
    }
    serve::trace::point("after the evaluation ask");
    // What rides with whatever this Stop still says: the drift line and
    // the running-evaluation line.
    let mut riders: Vec<String> =
        drift_note.map(str::to_string).into_iter().chain(elsewhere_note).chain(turn_say).collect();

    // NO JUDGEMENT ASK AND NO RULE-UPKEEP ASK HERE. The owner's
    // "1x per sessie is meer dan voldoende" and
    // "liever 1 blok dan random continu lopen zeuren - daar dient de eval
    // voor". What does not hold a turn here - the items that fired
    // repeatedly since they were last judged, and the rules the trial has
    // not decided - is asked inside the project's evaluation only: its
    // frozen judgement list, its batch and its A4 list (`serve::
    // eval_session`), at most once per 16 hours per project. A Stop still
    // holds for what is about the session's OWN doing (setup, a decision
    // to capture, a fact it stored on a full place, a Response Guard
    // block) and for the evaluation ask itself.

    // The stale-rule guard (`serve::stale_guard`) - AFTER both the
    // Response Guard above and Lane C's capture guard just above, on
    // purpose: it never overrides either, only fills the silence when
    // neither had anything to say. See `stale_guard_stop_check`'s own
    // doc comment for the full doctrine.
    //
    // GATED ON `is_subagent`: settling one outstanding entry here
    // (`stale_guard::item_settled`) is itself a `revise` or a `retract`,
    // the same tool-server write `crowding_debt` above already makes
    // under a session identity a subagent shares with the owner's own -
    // the same false-record risk, on top of the same wasted agent run
    // for a maintenance question the owner will never see. A pending
    // WARN still loses to a maintenance BLOCK whenever this DOES run -
    // only once NEITHER has anything to say does the WARN, if any,
    // finally reach the owner, on the very last line below.
    if !is_subagent && !copy {
        if let Some(output) = stale_guard_stop_check(db_path, &session_id, actor, &turn_covered) {
            return Some(output);
        }
    }
    serve::trace::point("after the stale-rule guard");
    // Held for no debt in this Stop: every lease this session holds goes
    // back, so the next session asked holds.
    if !is_subagent && !no_record {
        serve::holder::release(db_path, &session_id);
    }
    // The plain line of a conversation that does not own the tidy step: said once
    // per (this conversation, its owner), and marked as said only here, where it
    // really goes out (a Stop that held or returned earlier never used it up).
    if let Some(owner) = order_say {
        let line = serve::order_earlier::not_yours_line();
        if no_record {
            riders.push(line);
        } else if let Some(line) = said_once_keyed(db_path, &session_id, &format!("order-owner:{owner}"), line) {
            riders.push(line);
        }
    }
    let warn_text = match (warn_text, riders.is_empty()) {
        (Some(text), false) => Some(format!("{}\n\n{text}", riders.join("\n\n"))),
        (None, false) => Some(riders.join("\n\n")),
        (text, true) => text,
    };
    warn_text.map(|text| HookOutput::Warn { text })
}
