use super::*;

/// Each shown fact with the values it is anchored to, for the excerpt of
/// where it fired (`deliver::record_delivery_around_anchors`).
/// Where a PROMPT fired an item, for the log: "(prompt)" and the anchor or
/// moment words of the item that this prompt matched - never the prompt's own
/// text, which is the owner's and must not land in an append-only log.
pub(crate) fn prompt_place(bindings: &[model::item::Binding], input: &ServeInput) -> String {
    let mut words: Vec<String> = Vec::new();
    for binding in bindings {
        let word = match binding {
            model::item::Binding::Moment(action) if input.moments.contains(action) => action.as_str().to_string(),
            model::item::Binding::Target { kind, value } if input.targets.contains(&(*kind, value.clone())) => {
                model::normalize::last_segment(&model::normalize::normalize_target(value)).to_string()
            }
            _ => continue,
        };
        if !words.contains(&word) {
            words.push(word);
        }
    }
    match words.is_empty() {
        true => "(prompt)".to_string(),
        false => format!("(prompt) {}", words.join(", ")),
    }
}

pub(crate) fn anchors_of(shown: &[RankedItem]) -> Vec<(String, Vec<String>)> {
    shown
        .iter()
        .map(|r| {
            let anchors = r
                .item
                .bindings
                .iter()
                .filter_map(|b| match b {
                    model::item::Binding::Target { value, .. } => Some(value.clone()),
                    _ => None,
                })
                .collect();
            (r.id.clone(), anchors)
        })
        .collect()
}

pub(crate) fn hook_inner(db_path: &Path, payload_text: Option<String>, actor: &str, no_record: bool) -> Option<HookOutput> {
    serve::trace::point("start");
    // A COPY store (marker beside it) never records: it behaves as `--no-record`,
    // except that the once-per-context counts and the telemetry sidecar still work.
    let copy = serve::store_dir::is_copy(db_path);
    let no_record = no_record || copy;
    let remember_shown = !no_record || copy;
    let _hold = serve::store_dir::hold_for(db_path, no_record);
    // `payload_text` is `Some` only when the caller already read stdin (see
    // `cmd_hook`'s `--diagnose` path, which has to read it to say anything
    // about it). stdin can only be consumed once, so it is read HERE for a
    // normal run and handed over for that one.
    let raw = match payload_text {
        Some(text) => text,
        None => {
            let mut raw = String::new();
            std::io::stdin().read_to_string(&mut raw).ok()?;
            raw
        }
    };
    let mut payload: Value = serde_json::from_str(&raw).ok()?;
    // A command too long to be read in one piece is kept as it came in, for the guards that
    // refuse: they read it piece by piece (`serve::input::pieces`), so the cut below hides
    // nothing from them.
    let uncut_pieces: Vec<Value> = serve::input::uncut_command(&payload)
        .map(|command| serve::input::pieces(&command).into_iter().map(|piece| serde_json::json!({ "command": piece })).collect())
        .unwrap_or_default();
    // Extreme input is cut before anything reads it (`serve::input::clamp_payload`).
    serve::input::clamp_payload(&mut payload);

    let event_name = payload
        .get("hook_event_name")
        .and_then(|v| v.as_str())
        .unwrap_or("PreToolUse")
        .to_string();

    let session_id = resolve_session_id(&payload);
    // The per-session state files stay small: note that this session is in use, and once a day
    // drop the entries of sessions unused for 90 days (`serve::session_upkeep`).
    if !no_record {
        let now = time::now_unix();
        serve::session_upkeep::touch(db_path, &session_id, now);
        if event_name == "SessionStart" {
            serve::session_upkeep::prune_if_due(db_path, now);
            // A failure of THOR's own hook that was the last line of a session whose Stop never
            // came again is recorded here, by any later session (`attest::record_held_hook_faults`).
            serve::attest::record_held_hook_faults_at(db_path);
        }
    }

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
    if event_name == "Stop" {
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
                        serve::attest::record_foreign_write_verifications(&mut store, &session_id);
                    }
                    // A hook Claude Code could not start leaves a record in
                    // the transcript and nothing in THOR: written to the log
                    // here, so the evaluation's machine section can say so.
                    if budget.allow(db_path, "hook faults", true) {
                        let more = || budget.allow(db_path, "hook faults", true);
                        serve::attest::record_hook_faults_until(&mut store, &session_id, serve::claude_dirs::projects_dir().as_deref(), &more);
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
        // `respond.rs`'s own "READER SCOPE" doc comment, right above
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
                let (last_prompt, commands) = turn_view_from_payload(&payload);
                let verdict = respond::guard_verdict_in_turn(
                    rulebook_text.as_deref(),
                    msg,
                    &last_prompt,
                    reader_is_an_agent,
                    citation_lookup,
                    &commands,
                );
                record_reply_in_corpus(db_path, &payload, &session_id, msg, &last_prompt, &commands, &verdict, no_record);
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
                    return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": parts.join("\n\n") })));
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
        // Stop of this session, and the first-Stop gate (Q10) reads this
        // count. It must not be taken only when nothing earlier had returned,
        // so a session whose replies the guard always held was never counted
        // and never reached its second Stop. A subagent's Stop is work of its
        // session, never a Stop that counts or can be held.
        let stop_now = time::now_unix();
        if is_subagent {
            usefulness::record_hook_event(db_path, stop_project.as_deref(), &session_id, true, stop_now, usefulness::HookEventKind::Other);
        } else {
            usefulness::record_main_stop(db_path, stop_project.as_deref(), &session_id, stop_now);
        }
        // FORMAT DRIFT (D14): this session's transcript is in a shape THOR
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
            let (last_prompt, commands) = turn_view_from_payload(&payload);
            let verdict = respond::guard_verdict_in_turn(
                rulebook_text.as_deref(),
                msg,
                &last_prompt,
                reader_is_an_agent,
                citation_lookup,
                &commands,
            );
            record_reply_in_corpus(db_path, &payload, &session_id, msg, &last_prompt, &commands, &verdict, no_record);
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
                return Some(HookOutput::Decision(serde_json::json!({
                    "decision": "block",
                    "reason": with_resumed(text),
                })));
            }
            verdict.warn_reason
        };
        // The Response Guard had no block: a finished machine pass holds this
        // Stop once, with the start note (and the guard's warning, if any).
        if let Some(note) = resumed_note {
            let reason = match warn_text {
                Some(warning) => format!("{note}\n\n{warning}"),
                None => note,
            };
            return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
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
            Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": text })))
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
            if let Some(reason) = no_project_stop_hold(db_path, &payload, &session_id, stop_root.as_deref(), stop_project.as_deref()) {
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

        // THE EVALUATION DEBT (moved ahead of the judgement debt
        // below; its own trigger rewritten SEVEN TIMES, three of them on
        // Three - see `usefulness`'s own
        // "evaluation debt" section for the full story). Everything below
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
        // THE ACCRUAL ITSELF (`usefulness::record_hook_event`, fifth
        // rewrite) RUNS UNCONDITIONALLY FOR EVERY STOP OF A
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
        // NO LONGER GATED ONCE PER SESSION (fourth
        // rewrite - decision by the owner: he does not want to ever have to
        // run an evaluation himself, and a debt that could be waited out
        // once per session was not enough). `evaluation_debt` below now
        // decides the whole thing on its own, reading the accrual `record_
        // hook_event` just computed rather than measuring anything itself.
        // The debt now BLOCKS THE FIRST STOP OF EVERY TURN for as long as it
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
        if !is_subagent && budget.allow(db_path, "evaluation ask", true) {
            match stop_eval_decision(db_path, &session_id, stop_root.as_deref(), stop_project.as_deref(), drift_note.is_none(), no_record) {
                EvalStop::Ask(reason) => {
                    return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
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
        return warn_text.map(|text| HookOutput::Warn { text });
    }

    // The session's own working directory, and the two project answers
    // resolved from it - all resolved ONCE for every surface below. Claude
    // Code puts the session's working directory in "cwd" on every hook
    // payload; a payload without one falls back to this process' own
    // directory rather than assuming. `session_cwd` is kept (not just
    // consumed into a project key) because the hard guards
    // (`pre_tool_guard_block` below) also need a real filesystem root to
    // prove a check's own currency against - the top of its checkout
    // (`project::guard_root`), not the folder itself. An unresolvable
    // project means the global layer only (project::applies_to says why that
    // is the safe direction); an unresolvable cwd means that guard can never
    // prove currency for anything, so it never blocks either (see
    // `absent_guard::find_violation`'s own `root: Option<&Path>`).
    //
    // TWO PROJECT ANSWERS, on purpose. `folder_project` is the folder's own
    // answer: what a session is SHOWN (session start, the prompt and
    // pre-tool serving) stays scoped to where it stands. `session_project`
    // (`project::session_project`) falls back to the project this session
    // last worked in when the folder belongs to none - the answer the work
    // clock, the evaluation and the hard guards use, so a `cd` into a scratch
    // folder never switches a project's guards off (D4): its text guards
    // through this answer, its path guards through `project::guard_root`.
    let session_cwd = payload
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok());
    let folder_project = session_cwd.as_deref().and_then(project::resolve_project);

    // THE EVALUATION DEBT'S OWN ACCRUAL (`usefulness::record_hook_event`,
    // fifth rewrite - see `usefulness`'s own "evaluation debt"
    // section): every hook event of a session inside a project counts
    // toward how long it has worked there, not only `Stop` (which also
    // calls this same function, in its own arm above) - `SessionStart`,
    // `UserPromptSubmit` and `PreToolUse` (this match's own three arms
    // below) all reach here first. Unconditioned by `is_subagent`, on
    // purpose: a subagent's own events still count as work of ITS session
    // (see that function's own doc comment) even though only a main
    // session's `Stop` can ever be blocked for it. Deliberately store-free -
    // it reads and writes only the small sidecar beside `db_path`, never
    // `EventStore::new` below - which is what keeps this affordable on
    // EVERY `PreToolUse` call rather than only at `Stop`.
    //
    // THE RISK CLASSIFICATION (sixth rewrite - see `usefulness`'s
    // own "the repeat's own risk" doc comment) is decided here, straight off
    // the raw payload, before the match below ever parses `tool_name`/
    // `file_path` for its own purposes: `usefulness::classify_hook_event`
    // needs nothing but these borrowed fields, all already sitting in
    // `payload` regardless of which of the three event shapes this actually
    // is - a field that means nothing for a given shape (`tool_name` on a
    // `SessionStart`, `source` on a `PreToolUse`) simply reads back empty/
    // `None` and classifies as `Other`, exactly as it should. `command` is
    // read the same generic way the informational surface below already
    // does (`absent_guard::proposed_command` - "nothing here hard-codes
    // that name"), so a `Bash` or `PowerShell` call alike is recognised.
    // The same fallback the Stop arm uses: work done after a `cd` into a
    // folder that belongs to no project still counts toward the project this
    // session was working in. The evaluation and the hard guards below use
    // this same answer; only serving keeps the folder's own.
    serve::trace::point("before the session's project");
    let session_project = project::session_project(db_path, &session_id, session_cwd.as_deref());
    // This session's accrued work in its project, as of this very event: what
    // a skill call opening the evaluation routine is judged by (whether the
    // evaluation is due now, `skill_call_answer`).
    let hook_work = if session_project.is_some() {
        let hook_tool_input = payload.get("tool_input");
        let hook_tool_name = payload.get("tool_name").and_then(|v| v.as_str()).unwrap_or("");
        let hook_file_path = hook_tool_input.and_then(|t| t.get("file_path")).and_then(|v| v.as_str());
        let hook_command = absent_guard::proposed_command(hook_tool_input);
        let hook_source = payload.get("source").and_then(|v| v.as_str());
        let event_kind = usefulness::classify_hook_event(&event_name, hook_tool_name, hook_file_path, hook_command, hook_source);
        usefulness::record_hook_event(db_path, session_project.as_deref(), &session_id, false, time::now_unix(), event_kind)
    } else {
        None
    };

    serve::trace::point("after the work record");
    // LEFTOVER SCRIPTS (`serve::leftover_scripts`): a script file this call is
    // about to write outside any git repository is noted, when the owner named
    // a tools folder, so the turn end can ask what to keep. Every other call
    // costs a tool-name comparison and an extension check, no disk read.
    if event_name == "PreToolUse" {
        serve::leftover_scripts::record_write(
            db_path,
            &session_id,
            payload.get("agent_id").and_then(|v| v.as_str()),
            payload.get("tool_name").and_then(|v| v.as_str()).unwrap_or(""),
            payload.get("tool_input"),
            session_cwd.as_deref(),
            time::now_unix(),
        );
    }

    serve::trace::point("before the store is opened");
    let mut store = serve::store_dir::open_for_hook(db_path)?;

    serve::trace::point("store open");
    match event_name.as_str() {
        "SessionStart" => {
            // The plan follows Claude Code's own file when it was only ever
            // detected (an upgrade or a downgrade); a plan the user confirmed
            // or told is left alone. Best effort, never a reason to lose a start.
            if let Some(file) = serve::plan::default_claude_json() {
                serve::plan::refresh_detected(db_path, &file);
            }
            // Surface 1. Claude Code's own SessionStart payload carries the
            // session's working directory under "cwd"; resolve "the current
            // project" from it through the one place that does this
            // (project::resolve_project - a marker file wins, else the git
            // root's basename, else global-only). A payload with no "cwd" at
            // all (never observed from Claude Code itself, but this channel
            // must degrade rather than assume) falls back to this process'
            // own working directory.
            //
            // No subagent gate on the standing-rules block below: confirmed
            // Against Claude Code's own hooks documentation that
            // `SessionStart` fires ONLY in the main session and never inside
            // a subagent at all, so a subagent check on that block can never
            // execute - it was removed as dead code that looked like
            // protection (see `INJECTION-FRAMING.md`'s own addendum and
            // `payload_is_from_a_subagent`'s doc comment, which now gates the
            // three surfaces that actually DO fire inside a subagent). The
            // compact reminder below still checks it anyway, defensively -
            // see `session_start::compact_reminder`'s own doc comment for
            // why that is not the same dead code again.
            // Where the log stands right now, so the crowding debt at Stop can
            // tell what THIS session wrote from what was already there. It
            // cannot use the session id for that: every write through the tool
            // server is stamped with a constant, never the caller's own
            // session - see `crowding_debt`.
            record_session_watermark(db_path, &session_id);
            // A new start (also a resume or a compaction, which lose what the
            // agent was shown): what it has been shown so far no longer counts.
            if remember_shown {
                serve::repeat::reset(db_path, &serve::repeat::key_for(&session_id, None));
            }
            // THE OWNER'S GO, once: a rule whose requires check is
            // answered by an approval marker ("go-<name>") is marked so that
            // only the owner's own message answers it from now on. A write by
            // THOR itself, idempotent, never again once a rule carried the tag.
            if !no_record && !payload_is_from_a_subagent(&payload) {
                model::store::migrate_owner_approval(&mut store, &session_id);
            }

            let candidates = serve::live::always_candidates(&store);
            let decay = DecayContext::load(&store);
            // A headless session (`claude -p`) is not served what is written for
            // the owner's interactive chat (`session_start::INTERACTIVE_ONLY_TAG`).
            let kind = session_kind(&payload);
            let (items, left_out) = session_start::split_for_session_start(
                serve::decay::retain_live(session_start::select(&candidates, folder_project.as_deref()), &decay),
                kind.headless,
            );
            if !no_record {
                serve::volume::record_entrypoint(db_path, &session_id, &kind.entrypoint, kind.from, kind.headless, &left_out);
            }
            // THE BLOCK STAYS UNDER WHAT CLAUDE CODE SHOWS WHOLE. A
            // hook output over 10,000 characters is kept in a file and the
            // agent sees only its first 2 KB; THOR must not count every rule of
            // such a block as shown. So the standing rules take their room first
            // (`STANDING_BLOCK_LIMIT_BYTES`, which keeps a reserve for the two lines
            // that must always be shown), the extras (compaction reminder,
            // registration notice, open points) get what is left, and only the
            // rules that really are in the block are recorded as shown.
            //
            // The compaction reminder has its own gate, at its own call site,
            // deliberately never chained onto the rules' early return: a
            // session with no live Always item must still get it when it just
            // went through a compaction (see `session_start::compact_
            // reminder`'s own doc comment).
            let source = payload.get("source").and_then(|v| v.as_str());
            // THE FULL-PLACE POINTS AN OLDER BUILD LEFT: judged
            // again under the current rule before they are counted - see
            // `eval_session::refresh_old_anchor_full_points`.
            if !no_record && !payload_is_from_a_subagent(&payload) {
                if let Some(project) = folder_project.as_deref() {
                    serve::eval_session::refresh_old_anchor_full_points(&mut store, project);
                }
            }
            // Every line besides the standing rules (compaction reminder, registration
            // notice, open points, copy line, missing program, work folders, copy down):
            // built by `session_start::start_extras`, which doctor calls too.
            let mut extras = session_start::start_extras(
                &store,
                db_path,
                folder_project.as_deref(),
                &session_start::ExtrasFor {
                    source,
                    headless: kind.headless,
                    attended: kind_is_attended(&kind),
                    subagent: payload_is_from_a_subagent(&payload),
                    record: !no_record,
                    copy,
                    refresh_copy: true,
                },
            );
            // A git folder THOR has no memory for yet says so, with the one command that fixes it.
            if !kind.headless && !payload_is_from_a_subagent(&payload) && !copy {
                if let Some(cwd) = session_cwd.as_deref() {
                    let install = serve::changelog_flow::install_command();
                    extras.extend(session_start::unregistered_repo_line(&store, cwd, folder_project.as_deref(), &install, db_path));
                }
            }
            // A session in a folder that belongs to no project is told to propose
            // a folder for this work and to move there (`other_project`). Not for a
            // headless session, a subagent or a read-only copy.
            // The line is never cut (its room is reserved before the standing rules
            // are fitted), and it names the project folders THOR knows. Delivered
            // here, so the first prompt of this session does not repeat it.
            let mut rules_limit = model::item::STANDING_BLOCK_LIMIT_BYTES;
            if folder_project.is_none() && !kind.headless && !payload_is_from_a_subagent(&payload) && !copy {
                // Only here the line's room is taken from the rules: a project keeps its whole budget.
                rules_limit = model::item::NO_PROJECT_STANDING_LIMIT_BYTES;
                let known = serve::other_project::known_folders(&store, serve::other_project::KNOWN_FOLDERS_MAX);
                extras.push(serve::other_project::no_project_line_with(&known));
                if !no_record {
                    let _ = said_once_keyed(db_path, &session_id, NO_PROJECT_LINE_KEY, String::new());
                }
            }
            // What this project's own sessions used lately ranks first.
            let recent = session_start::recent_in_project(db_path, folder_project.as_deref(), time::now_unix());
            let rules = session_start::render_within_ranked(
                &items,
                rules_limit,
                &recent,
            );
            let (rules_text, shown_ids, hidden) = match rules {
                Some(r) => (Some(r.text), r.shown, r.hidden),
                None => (None, Vec::new(), 0),
            };
            // The rules took their room first; the extras get what is left.
            let extras = session_start::fit_extras(rules_text.as_ref().map_or(0, |t| t.len()), extras);
            let block = rules_text.into_iter().chain(extras).collect::<Vec<String>>().join("\n\n");
            if block.is_empty() {
                return None;
            }

            // "session start" - the one trigger this surface can ever have:
            // every item here is the pinned `Always` block, never a reaction
            // to a particular file or command. See `ItemServed::trigger`'s
            // own doc comment for the other two shapes. Only what is in the
            // block counts as served.
            if !no_record {
                if !shown_ids.is_empty() {
                    deliver::record_delivery_with_trigger(
                        &mut store,
                        &session_id,
                        &session_id,
                        actor,
                        &time::now_iso8601(),
                        &shown_ids,
                        Some("session start"),
                    );
                }
                let shown: Vec<&str> = shown_ids.iter().map(String::as_str).collect();
                serve::volume::record_start(db_path, &session_id, &shown, hidden, block.len(), &left_out);
            } else if copy {
                deliver::copy_telemetry_served(db_path, &session_id, actor, &shown_ids, Some("session start"));
            }
            // No `verdicts` here - see `HookOutput::Context`'s own doc
            // comment: the classifier answers "is this a prohibition for the
            // thing about to happen", and session start proposes nothing at
            // all (it is the pinned `Always` block, not a reaction to a real
            // command or write) - empty is the honest answer, never a guess
            // dressed up as advice for every item shown.
            match decay_notice(&store, db_path, session_cwd.as_deref()) {
                Some(notice) => Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts: Vec::new() }),
                None => Some(HookOutput::Context { event_name, block, verdicts: Vec::new() }),
            }
        }
        "UserPromptSubmit" => {
            // Surface 3. Claude Code's UserPromptSubmit payload carries the
            // raw text under a top-level "prompt" field (never under
            // tool_input, which is a PreToolUse-only shape).
            let prompt_text = payload.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
            // A TURN STARTS: the snapshot of the previous turn is retired; the next shell
            // command of this turn takes a fresh one (`serve::turn_violation`).
            if !no_record && !payload_is_from_a_subagent(&payload) {
                serve::turn_violation::turn_started(db_path, &session_id);
                // THOR'S OWN RECORD OF WHAT THE OWNER TYPED (`serve::prompt_record`): every check that
                // accepts his words quotes this record, not the saved conversation an assistant could
                // append to. Keyed by the payload's own session id, the one the checks read.
                // Only a session a person reads: a headless run (`claude -p`, the SDKs) has no owner
                // typing, whatever its prompt says.
                if kind_is_attended(&session_kind(&payload)) {
                    let own_session = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or_default();
                    serve::prompt_record::record(db_path, own_session, prompt_text, time::now_unix());
                }
            }
            if prompt_text.trim().is_empty() {
                return None;
            }

            // Lane C, C1 (SPEC-ENFORCEMENT.md 2.1): flag a durable decision
            // for capture at Stop, independent of whether anything below
            // resolves for injection - a decision can be stated even when no
            // existing item matches this prompt's own keywords. See
            // `capture_flag`'s own doc comment; every failure here is silent.
            // NEVER for a subagent (`payload_is_from_a_subagent`'s own doc
            // comment) - a subagent's own task prompt is not the owner
            // stating anything - and never for a prompt that is another
            // session's message, a hand-back or a task notification
            // No decision of HIS is
            // stated there either.
            if !payload_is_from_a_subagent(&payload) && serve::prompt::is_owners_own_text(prompt_text) {
                capture_flag(&store, db_path, &session_id, prompt_text);
            }

            // The owner typed the evaluation command (`/t-eval` or
            // `/thor-eval`): the evaluation starts here, due or not, and the
            // session is told the three lists its report is held to
            // (`serve::eval_session`). Only the command itself counts - a
            // task that merely says to end with it has not started one - and
            // never in a prompt a subagent receives: no owner typed that.
            let typed = !payload_is_from_a_subagent(&payload)
                && serve::eval_session::prompt_starts_evaluation(prompt_text, &serve::eval_session::command_names(db_path));
            let eval_note = if typed && !no_record && !diagnose_run() {
                session_project.as_deref().and_then(|p| {
                    // No evaluation starts in a session whose tool server is
                    // older than the installed one: its report could not count.
                    if let Some(line) = stale_tool_server_line(&session_id, db_path) {
                        return Some(not_started_in_a_stale_session(&line));
                    }
                    match serve::eval_session::try_start(db_path, &mut store, &session_id, p, "command") {
                        Ok(started) => Some(match started.fresh {
                            true => serve::thor_changes::with_start_note_part(serve::eval_session::start_note(&started.start), &store, db_path, p),
                            false => serve::eval_session::continue_note(&started.start, true),
                        }),
                        // One project runs one evaluation at a time.
                        Err(serve::eval_session::StartRefused::RunningElsewhere { start, idle_minutes }) => {
                            Some(serve::eval_session::running_elsewhere_note(&start, idle_minutes))
                        }
                        Err(serve::eval_session::StartRefused::Store | serve::eval_session::StartRefused::SaidPending) => None,
                    }
                })
            } else {
                None
            };

            // WHOSE WORDS THESE ARE. A prompt that is a message from
            // another session, a subagent's hand-back, a task notification or
            // a local-command echo is not something the owner typed: its words
            // draw no facts here
            // through its own command and file anchors). Only the owner's own
            // typing also draws facts.
            let reader = serve::repeat::key_for(&session_id, payload.get("agent_id").and_then(|v| v.as_str()));
            if !serve::prompt::is_owners_own_text(prompt_text) {
                return eval_note.map(|block| HookOutput::Context { event_name, block, verdicts: Vec::new() });
            }

            // A conversation in a folder of no project whose start never told the
            // assistant (a resumed one, or one whose start block is long gone) is
            // told at its first prompt, once.
            serve::trace::point("prompt: before the no-project line");
            let eval_note = match (eval_note, no_project_prompt_line(&store, db_path, &payload, &session_id, folder_project.as_deref(), no_record || copy)) {
                (Some(note), Some(line)) => Some(format!("{note}\n\n{line}")),
                (None, Some(line)) => Some(line),
                (note, None) => note,
            };
            // The prompt names ANOTHER project that has its own folder: the
            // assistant is told to propose a session there (`other_project`).
            // Said once per session and project, not with every message that names
            // the other project. A run that records nothing says it without remembering.
            serve::trace::point("prompt: before the other-project line");
            let other_note = serve::other_project::named_in_prompt(&store, prompt_text, session_project.as_deref()).and_then(|other| {
                let line = serve::other_project::prompt_note(&other);
                match no_record {
                    true => Some(line),
                    false => said_once_keyed(db_path, &session_id, &serve::other_project::once_key(&other), line),
                }
            });
            let eval_note = match (eval_note, other_note) {
                (Some(note), Some(other)) => Some(format!("{note}\n\n{other}")),
                (None, Some(other)) => Some(other),
                (note, None) => note,
            };
            // The prompt names a subject that has notes but no folder: the assistant is told
            // to offer one, once per session per name (`other_project::folderless_line`).
            serve::trace::point("prompt: before the folderless line");
            let folderless = if no_record || session_kind(&payload).headless || payload_is_from_a_subagent(&payload) {
                None
            } else {
                serve::other_project::folderless_named_in_prompt(&store, prompt_text, session_project.as_deref()).and_then(|f| {
                    let key = format!("folderless:{}", model::checkout::project_match_key(&f.project));
                    said_once_keyed(db_path, &session_id, &key, serve::other_project::folderless_line(&f.project, f.notes))
                })
            };
            let eval_note = match (eval_note, folderless) {
                (Some(note), Some(line)) => Some(format!("{note}\n\n{line}")),
                (None, Some(line)) => Some(line),
                (note, None) => note,
            };
            // THE OVERFLOW PINS: pinned notes the full session start
            // block could not take, written on the owner's own go. Delivered whole here, at the
            // first prompt of each context, within the same size limit as a session start.
            let eval_note = {
                serve::trace::point("prompt: before the overflow pins");
                let overflow = serve::live::always_candidates(&store);
                let decay = DecayContext::load(&store);
                let (items, _) = session_start::split_for_session_start(
                    serve::decay::retain_live(session_start::select_overflow(&overflow, folder_project.as_deref()), &decay),
                    session_kind(&payload).headless,
                );
                let fresh = serve::repeat::unseen(db_path, &reader, &items);
                let rendered = session_start::render_within(&fresh, model::item::HOOK_OUTPUT_LIMIT_BYTES);
                match rendered {
                    Some(r) if !r.shown.is_empty() => {
                        if remember_shown {
                            serve::repeat::mark_seen(db_path, &reader, &r.shown);
                        }
                        if !no_record {
                            deliver::record_delivery_with_trigger(
                                &mut store,
                                &session_id,
                                &session_id,
                                actor,
                                &time::now_iso8601(),
                                &r.shown,
                                Some("first prompt"),
                            );
                        }
                        match eval_note {
                            Some(note) => Some(format!("{note}\n\n{}", r.text)),
                            None => Some(r.text),
                        }
                    }
                    _ => eval_note,
                }
            };
            serve::trace::point("prompt: before every note is read");
            let candidates = serve::live::live_items(&store);
            let mut input = prompt::resolve(prompt_text, &candidates);
            input.project = folder_project.clone();
            // A subject's own notes (bound to its project, not pinned) come up at the prompts
            // that share a word with them (`other_project::narrow_to_prompt`).
            serve::trace::point("prompt: the prompt was matched");
            let in_topic_folder = session_cwd.as_deref().is_some_and(serve::other_project::is_topic_folder);
            let candidates = match folder_project.as_deref() {
                Some(project) if in_topic_folder => serve::other_project::narrow_to_prompt(candidates, project, prompt_text, &mut input),
                _ => candidates,
            };
            if input.is_empty() {
                return eval_note.map(|block| HookOutput::Context { event_name, block, verdicts: Vec::new() });
            }
            let decay = DecayContext::load(&store);
            let all = session_start::for_session_kind(
                serve::decay::retain_live_at(serve::rank::select(&candidates, &input), &decay, &input),
                session_kind(&payload).headless,
            );
            let arranged = serve::repeat::arrange(db_path, &reader, &all, remember_shown);
            if !no_record {
                serve::volume::record_showing(db_path, &session_id, &arranged.displayed_ids(), arranged.suppressed);
            }
            let selection = arranged.selection;
            let rendered = render::render_text(&selection, &input);
            let block = match (rendered, eval_note) {
                (Some(rendered), Some(note)) => format!("{note}\n\n{rendered}"),
                (Some(rendered), None) => rendered,
                (None, Some(note)) => return Some(HookOutput::Context { event_name, block: note, verdicts: Vec::new() }),
                (None, None) => return None,
            };
            // The place a prompt fired an item is "(prompt)" and the anchor or
            // moment word that matched - never the owner's own words: the log
            // is append-only and keeps no prompt text.
            if !no_record {
                for ranked in &selection.shown {
                    let place = prompt_place(&ranked.item.bindings, &input);
                    deliver::record_delivery_with_trigger(
                        &mut store,
                        &session_id,
                        &session_id,
                        actor,
                        &time::now_iso8601(),
                        std::slice::from_ref(&ranked.id),
                        Some(&place),
                    );
                }
            } else if copy {
                for ranked in &selection.shown {
                    let place = prompt_place(&ranked.item.bindings, &input);
                    deliver::copy_telemetry_served(db_path, &session_id, actor, std::slice::from_ref(&ranked.id), Some(&place));
                }
            }
            // No `verdicts` here either, for the identical reason session
            // start carries none: a raw prompt is neither a proposed command
            // nor proposed content (`prompt::resolve` never calls
            // `add_command`/`add_file`), so there is nothing for the
            // classifier to catch anything IN.
            Some(HookOutput::Context { event_name, block, verdicts: Vec::new() })
        }
        _ => {
            // Surface 2 (PreToolUse, and the safe default for any event name
            // this hook does not otherwise recognise).
            let tool_input = payload.get("tool_input");
            let file_path = tool_input.and_then(|t| t.get("file_path")).and_then(|v| v.as_str());
            let tool_name = payload.get("tool_name").and_then(|v| v.as_str()).unwrap_or("");
            // THE FIRST CALL OF A TURN THAT IS NOT READ-ONLY takes the snapshot of the
            // forbidden-text checks (`serve::turn_violation`), before it runs: forbidden
            // text can come in through a shell, an MCP file tool, a notebook edit. A
            // turn made of reads only never takes one.
            if !no_record && serve::turn_violation::takes_snapshot(tool_name) {
                turn_violation_snapshot(&store, db_path, &session_id, session_cwd.as_deref(), folder_project.as_deref(), session_project.as_deref());
            }

            // OPENING THE EVALUATION ROUTINE AS A SKILL (`serve::eval_session`),
            // before any guard can return. It starts an evaluation ONLY while
            // the evaluation is due - the Stop hook would ask for it now -
            // and never a second one: an evaluation already open in this
            // session is named again with its start note. Otherwise nothing
            // starts and the call gets one plain answer: which evaluation is
            // already open elsewhere, or that none is due.
            let eval_note = match session_project.as_deref() {
                Some(project)
                    if serve::eval_session::call_starts_evaluation(tool_name, tool_input, &serve::eval_session::command_names(db_path)) =>
                {
                    Some(skill_call_answer(&mut store, db_path, &session_id, project, hook_work.as_ref(), &payload, no_record))
                }
                _ => None,
            };

            // Lane C, C3 (SPEC-ENFORCEMENT.md 2.3): the wrong-sink check,
            // BEFORE anything else in this arm. Deliberately narrow - see
            // `capture_sink_check` / `capture::sink_verdict`'s own doc
            // comments. NEVER for a subagent (`payload_is_from_a_subagent`'s
            // own doc comment). A `Block` (an ACTUAL judge verdict, still
            // unpaid) stops the tool call outright; a `Warn` (C1's own
            // cheap, provisional rulebook match - possibly all that exists
            // yet, before this turn's Stop has run) never blocks, only rides
            // along as visible context below.
            let sink_verdict = if payload_is_from_a_subagent(&payload) {
                capture::SinkVerdict::Allow
            } else {
                capture_sink_check(&store, db_path, &session_id, file_path)
            };
            if let capture::SinkVerdict::Block(reason) = sink_verdict {
                return Some(HookOutput::Decision(serde_json::json!({
                    "decision": "block",
                    "reason": reason,
                })));
            }
            let sink_warning = match sink_verdict {
                capture::SinkVerdict::Warn(reason) => Some(reason),
                _ => None,
            };

            // THE UNPIN GATE (`serve::unpin_gate`). First: no Edit, Write or shell call may name
            // the record file the gate keeps beside the memory. Then the WITNESS: a call that
            // takes a pinned note down (unpin, revise, retract) whose reason quotes a whole
            // message the owner typed about that note is checked against this session's
            // transcript here, because only the hook can see it; the tool server accepts such a
            // quote only when this left its record. The hook never blocks a take-down itself.
            if let Some(reason) = serve::unpin_gate::protected_file_refusal(tool_name, tool_input, Some(db_path), payload.get("cwd").and_then(|c| c.as_str())) {
                return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
            }
            // No shell command runs THOR's own hook by hand: that would write a line into the record
            // of what the owner typed that he never typed (`serve::hook_forge`).
            // Both guards read the call as it was cut, and every piece of a command that was too
            // long to be read whole.
            serve::trace::point("before the wall");
            let protected = serve::write_guard::Protected::current(db_path)
                .and_name_lock_in_store(&[serve::unpin_gate::PROTECTED_FILE, serve::prompt_record::FILE]);
            for input in std::iter::once(tool_input).chain(uncut_pieces.iter().map(Some)) {
                if let Some(reason) = serve::hook_forge::refusal(tool_name, input) {
                    return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
                }
                // The files only Claude Code and THOR write (saved conversations, the memory's folder,
                // THOR's programs): no call may write to them (`serve::write_guard`).
                if let Some(reason) = serve::write_guard::refusal(&protected, tool_name, input, payload.get("cwd").and_then(|c| c.as_str())) {
                    return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
                }
            }
            // A probe (`--no-record`) writes nothing, the record of the owner's go included: a
            // probe that hook_forge lets through must not be a way to leave one.
            if !no_record && (serve::unpin_gate::is_gated_call(tool_name) || serve::unpin_gate::is_pin_call(tool_name)) {
                serve::unpin_gate::witness(db_path, &payload, time::now_unix());
            }

            // THE HARD GUARDS, all decided by `serve::guard_verdict::pre_tool`
            // in hook order: the file write, then the command (its shell writes
            // first, then a forbidden literal in the command itself), then the
            // conditional guard - the only arm that catches an OMISSION. See
            // that module's own doc comment for each arm's doctrine and for why
            // the order stands. Independent of Lane C above: they fire on the
            // write or command about to happen, never on a stated decision, so
            // unlike C3 they are never gated on `payload_is_from_a_subagent` -
            // there is no notion of "the owner's own debt" to gate on, and a
            // subagent's write can violate an anchored, still-current rule
            // exactly as easily as the owner's own.
            //
            // THE ROOT IS THE TOP OF THE CHECKOUT (`project::guard_root`),
            // not the working folder: a session standing in a subfolder
            // resolved every check path under that subfolder, so a required
            // line in the checkout's own NOTES.md was never guarded from
            // there. After a drift into a folder of no project it is the
            // registered checkout of the project the session kept, so the
            // path-anchored guards stay on for that project's own files too
            // (D4). A relative path in the call is still read against the
            // working folder itself (`guard_verdict::pre_tool`'s `cwd`).
            let guard_root = project::guard_root(
                &store,
                session_cwd.as_deref(),
                folder_project.as_deref(),
                session_project.as_deref(),
            );
            serve::trace::point("before the rules");
            // THE OWNER'S GO: a rule marked owner-approval is
            // answered only by the owner's own words in this session's main
            // transcript - read only when such a rule is reached.
            let owner_words = || owner_words_of(db_path, &payload, &session_id);
            // A CALL THAT IS NOTHING BUT THE OWNER'S WORDS (`owner_asked::is_grant_call`): a
            // comment line that runs nothing. When the quote is a whole message among his last
            // two, the call a rule refused last in this session may be repeated unchanged, once.
            // The answer says which of the three it is; a run that records nothing grants nothing.
            if serve::owner_asked::is_grant_call(tool_input) && !copy {
                let confirmed = owner_asked_words(tool_input, Some(&owner_words));
                let waiting = match (&confirmed, no_record) {
                    (Some(words), false) => serve::owner_asked::grant(db_path, &session_id, words, time::now_unix()),
                    _ => false,
                };
                let note = serve::owner_asked::grant_note(confirmed.is_some(), waiting);
                return Some(HookOutput::Context { event_name: event_name.clone(), block: note.to_string(), verdicts: Vec::new() });
            }
            // The rules that refuse read every piece of a too long command as well.
            for input in std::iter::once(tool_input).chain(uncut_pieces.iter().map(Some)) {
                if let Some(reason) = pre_tool_guard_block(
                    &store,
                    db_path,
                    &session_id,
                    tool_name,
                    input,
                    session_project.as_deref(),
                    guard_root.as_deref(),
                    session_cwd.as_deref(),
                    actor,
                    payload.get("tool_use_id").and_then(|v| v.as_str()),
                    Some(&owner_words),
                    tool_input,
                ) {
                    return Some(HookOutput::Decision(serde_json::json!({
                        "decision": "block",
                        "reason": reason,
                    })));
                }
            }

            serve::trace::point("after the rules");
            // THE WRITE MARKER: a THOR write this hook lets through
            // gets one more line of context, naming the call and the digest of
            // its arguments. Claude Code records it in the transcript as a
            // hook attachment of that call, after the tool finished; the Stop
            // then reads it back (`serve::attest::verify_write`) as proof that
            // the write passed this hook. A block returned above never gets it.
            let write_marker = serve::attest::write_marker(
                tool_name,
                payload.get("tool_use_id").and_then(|v| v.as_str()),
                tool_input,
            );
            let marker_event = event_name.clone();
            let served: Option<HookOutput> = 'served: {
                let mut input = ServeInput {
                    project: folder_project.clone(),
                    root: session_cwd.clone(),
                    dialect: serve::shell::dialect_for(tool_name),
                    ..Default::default()
                };
                if let Some(command) = absent_guard::proposed_command(tool_input) {
                    input.add_command(command);
                    // THE SCRIPT LOOK-THROUGH (item 71): the hosts and tool names
                    // inside a script this call runs, so a fact bound to them
                    // is offered too. After the guard above has decided, and
                    // informing only: nothing it finds can refuse a call.
                    if matches!(tool_name, "Bash" | "PowerShell") {
                        input.add_script_routes(tool_name, command, session_cwd.as_deref());
                    }
                } else {
                    // THE TOOL-NAME REACH THIS CLOSES. MEASURED: a Rule bound to
                    // Target command "Agent"/"Artifact"/"SendUserFile" was only
                    // ever matched inside the requires guard
                    // (`guard_verdict::requires`, which already reads the bare tool
                    // name as its own reach) - this surface built `input` from a
                    // Bash-style "command" field alone, so such a rule was never
                    // SERVED when the tool it names was actually called, and
                    // nine pinned rules had to stay on Always only to be seen at
                    // all. A tool call with no "command" field (every non-shell
                    // tool: Agent, Read, Write, Artifact, ...) now offers its own
                    // bare NAME the same way a shell command offers its own text,
                    // so a Command anchor naming a tool reaches that tool's own
                    // call - `add_command` gives it the identical moment/target/
                    // context derivation every other command anchor already
                    // gets, and a forbidden-literal check against a bare tool
                    // name stays harmless: this is the informational surface
                    // (`serve::serve`, rendered as context) - the hard guard
                    // (`guard_verdict::command`) still reads only a real "command"
                    // field via `absent_guard::proposed_command`, completely
                    // unaffected by this branch.
                    input.add_tool_name(tool_name);
                }
                if let Some(file_path) = file_path {
                    input.add_file(file_path);
                }
                let searched = searched_path(tool_name, tool_input);
                if let Some(searched) = searched {
                    // Only the PLACE, never the moments a file touch derives: a
                    // search acts on nothing, so it informs about what is anchored
                    // there and nothing more. `file` makes the `why` hint name it.
                    input.add_target(TargetKind::Path, searched);
                    input.file = Some(searched.to_string());
                }
                // The Remember moment (`intent::Action::Remember`): nothing
                // derives it from a command or file path (see `intent`'s own
                // closed vocabulary doc comment), so this is the one place a
                // call to this memory's own remember/revise tool ever turns into
                // that moment. See `is_remember_moment`'s own doc comment for why
                // only the tool-name SUFFIX is compared, never the whole name.
                if is_remember_moment(tool_name) {
                    input.add_moment(Action::Remember);
                }
                // The evaluation's start note leads whatever else this call says.
                let sink_warning = match (eval_note, sink_warning) {
                    (Some(note), Some(warning)) => Some(format!("{note}\n\n{warning}")),
                    (note, warning) => note.or(warning),
                };
                if input.is_empty() {
                    // Nothing else would render, but a provisional sink warning
                    // may still stand entirely on its own. Nothing was ever
                    // selected, so `verdicts` is empty here too - never a guess
                    // at what would have applied.
                    break 'served sink_warning.map(|block| HookOutput::Context { event_name, block, verdicts: Vec::new() });
                }
                serve::trace::point("before the notes are chosen");
                let served = serve::serve(&store, &input);
                serve::trace::point("the notes were chosen");
                // WHAT THIS CONTEXT HAS NOT SEEN YET (one showing
                // per context): a fact already shown in full to this
                // session or subagent is not shown again. Display only -
                // every refusal above ran before this and does not know of it.
                let reader = serve::repeat::key_for(&session_id, payload.get("agent_id").and_then(|v| v.as_str()));
                let arranged = serve::repeat::arrange(db_path, &reader, &served.all, remember_shown);
                if !no_record {
                    serve::volume::record_showing(db_path, &session_id, &arranged.displayed_ids(), arranged.suppressed);
                }
                serve::trace::point("the notes were arranged");
                let rendered = render::render_text(&arranged.selection, &input);
                let block = match (sink_warning, rendered) {
                    (Some(warning), Some(rendered)) => Some(format!("{warning}\n\n{rendered}")),
                    (Some(warning), None) => Some(warning),
                    (None, Some(rendered)) => Some(rendered),
                    (None, None) => None,
                };
                // THE CHANGELOG QUESTION, safety net: a git project with no answer on record is
                // asked at its first commit moment of a session (`serve::changelog_flow`).
                let flow_line = if input.moments.contains(&Action::Commit) && !copy && !payload_is_from_a_subagent(&payload) {
                    changelog_flow_line(db_path, &session_id, folder_project.as_deref(), session_cwd.as_deref(), no_record)
                } else {
                    None
                };
                let block = match (block, flow_line) {
                    (Some(block), Some(line)) => Some(format!("{block}\n\n{line}")),
                    (block, line) => block.or(line),
                };
                let Some(block) = block else { break 'served None };
                // Only a fact shown IN FULL is a serving (and so can owe a
                // judgement): a repeat that was left out is not one - the
                // recording below takes `arranged.selection.shown` alone.
                // THE ONE SURFACE WHERE `verdicts` IS EVER REAL: the moment of
                // action, the only one of the three hook events that proposes an
                // actual command or write. `input.command` is whatever was
                // already resolved above (the real command when there was one,
                // the tool-name fallback otherwise - the SAME text this call's
                // own selection already ran on, never a second derivation), and
                // `proposed_content` is the Write/Edit fragment when this tool
                // call carries one. See `check_rows`/`CheckRow` for the shape and
                // `Context`'s own doc comment for why this can never leak into
                // `block` itself.
                //
                // Built from `served.all`, never `served.selection.shown` alone -
                // see `check_rows`'s own doc comment for the defect that left a
                // real prohibition, outranked at its own anchor by heavier items,
                // invisible to any program reading this exact field. `shown_ids`
                // is the same set `ids` above already
                // names, read back out of `served.selection.shown` a second time
                // rather than reused from `ids` directly, because `check_rows`
                // wants `&str` borrows and `ids` is already-owned `String`s.
                let shown_ids: std::collections::HashSet<&str> = arranged.displayed_ids().into_iter().collect();
                let verdicts = check_rows(&served.all, &shown_ids, input.command.as_deref().unwrap_or(""), absent_guard::proposed_content(tool_name, tool_input).as_deref());
                // The command as typed wins over the file, never the tool-name
                // fallback `input.add_command` used above when there was no real
                // command (`absent_guard::proposed_command` returns `None` for
                // that case too - it is not "the command line as typed" the way
                // `ItemServed::trigger` means it, only a stand-in target). A
                // Bash-style call never carries both at once in a real payload
                // (see the comment above `input.add_command`/`add_file` a few
                // lines up), so the order only matters for a hand-built input.
                let trigger = absent_guard::proposed_command(tool_input).or(file_path).or(searched);
                // A call with neither command nor file (an Agent or MCP call)
                // fired the item by its tool name: say so, instead of leaving
                // the place blank.
                let trigger = trigger.or(Some(tool_name).filter(|t| !t.is_empty()));
                if !no_record {
                    // A fact reached only through a script is recorded with its
                    // route, so the evaluation shows where it fired.
                    let (direct, routed): (Vec<RankedItem>, Vec<RankedItem>) =
                        arranged.selection.shown.iter().cloned().partition(|r| r.via.is_none());
                    let served_at = time::now_iso8601();
                    deliver::record_delivery_around_anchors(
                        &mut store,
                        &session_id,
                        &session_id,
                        actor,
                        &served_at,
                        &anchors_of(&direct),
                        trigger,
                    );
                    for fact in &routed {
                        let route_trigger = trigger.map(|t| serve::rank::route_trigger(t, fact.via.as_deref().unwrap_or("")));
                        deliver::record_delivery_around_anchors(
                            &mut store,
                            &session_id,
                            &session_id,
                            actor,
                            &served_at,
                            &[(fact.id.clone(), Vec::new())],
                            route_trigger.as_deref(),
                        );
                    }
                } else if copy {
                    let ids: Vec<String> = arranged.selection.shown.iter().map(|r| r.id.clone()).collect();
                    deliver::copy_telemetry_served(db_path, &session_id, actor, &ids, trigger);
                }
                Some(HookOutput::Context { event_name, block, verdicts })
            };
            let Some(marker) = write_marker else { return served };
            Some(match served {
                Some(HookOutput::Context { event_name, block, verdicts }) => {
                    HookOutput::Context { event_name, block: format!("{block}\n{marker}"), verdicts }
                }
                Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts }) => {
                    HookOutput::ContextWithNotice { event_name, block: format!("{block}\n{marker}"), notice, verdicts }
                }
                Some(other) => other,
                None => HookOutput::Context { event_name: marker_event, block: marker, verdicts: Vec::new() },
            })
        }
    }
}
