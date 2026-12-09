use super::*;

/// The PreToolUse event (and the safe default for any event name the hook does not know): the guards, then the notes bound to the tool call.
pub(crate) fn hook_pre_tool(call: HookCall, mut store: EventStore) -> Option<HookOutput> {
    let HookCall { db_path, actor, no_record, copy, remember_shown, payload, session_id, event_name, session_cwd, folder_project, session_project, hook_work, .. } = call;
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
        return Some(HookOutput::block(reason));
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
        return Some(HookOutput::block(reason));
    }
    // No shell command runs THOR's own hook by hand: that would write a line into the record
    // of what the owner typed that he never typed (`serve::hook_forge`).
    serve::trace::point("before the wall");
    let protected = serve::write_guard::Protected::current(db_path)
        .and_name_lock_in_store(&[serve::unpin_gate::PROTECTED_FILE, serve::prompt_record::FILE]);
    if let Some(reason) = serve::hook_forge::refusal(tool_name, tool_input) {
        return Some(HookOutput::block(reason));
    }
    // The files only Claude Code and THOR write (saved conversations, the memory's folder,
    // THOR's programs): no call may write to them (`serve::write_guard`).
    if let Some(reason) = serve::write_guard::refusal(&protected, tool_name, tool_input, payload.get("cwd").and_then(|c| c.as_str())) {
        return Some(HookOutput::block(reason));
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
    let go_words = || go_words_of(db_path, &payload, &session_id);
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
    // Set when the memory could not be read: no rule was checked, the call goes through, and the
    // assistant and the person are told (`warn_memory_unreadable`).
    let mut unreadable: Option<String> = None;
    if let Some(reason) = pre_tool_guard_block(
        &store,
        db_path,
        &session_id,
        tool_name,
        tool_input,
        session_project.as_deref(),
        guard_root.as_deref(),
        session_cwd.as_deref(),
        actor,
        payload.get("tool_use_id").and_then(|v| v.as_str()),
        Some(&owner_words),
        Some(&go_words),
        tool_input,
        &mut unreadable,
    ) {
        return Some(HookOutput::block(reason));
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
    let marker_event_name = event_name.clone();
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
        if let Some(tool_input) = tool_input {
            input.add_call_input(tool_input);
            input.add_transcript(payload.get("transcript_path").and_then(|v| v.as_str()).map(PathBuf::from));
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
        let served = match serve::serve(&store, &input) {
            Ok(served) => served,
            Err(error) => {
                unreadable.get_or_insert(format!("{error:#}"));
                break 'served None;
            }
        };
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
    let result = match write_marker {
        Some(marker) => Some(match served {
            Some(HookOutput::Context { event_name, block, verdicts }) => {
                HookOutput::Context { event_name, block: format!("{block}\n{marker}"), verdicts }
            }
            Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts }) => {
                HookOutput::ContextWithNotice { event_name, block: format!("{block}\n{marker}"), notice, verdicts }
            }
            Some(other) => other,
            None => HookOutput::Context { event_name: marker_event, block: marker, verdicts: Vec::new() },
        }),
        None => served,
    };
    match unreadable {
        Some(failure) => warn_memory_unreadable(result, &failure, db_path, &session_id, &marker_event_name, no_record),
        None => result,
    }
}

/// A call judged while the memory could not be read. No rule was checked, so the call is not
/// refused (only a rule whose check ran may refuse, and THOR's own fault never blocks the owner's
/// work). It is never silent: the assistant is told on EVERY such call, and the person is told once
/// per session, in their language. A run that records nothing says it every time.
pub(crate) fn warn_memory_unreadable(
    out: Option<HookOutput>,
    failure: &str,
    db_path: &Path,
    session_id: &str,
    event_name: &str,
    no_record: bool,
) -> Option<HookOutput> {
    let line = format!(
        "[THOR] THOR could not read its memory ({failure}), so no rule was checked for this call and no note is shown with it. The call was let through. Run THOR's doctor on this memory ({}) to find out why, and tell the person in one plain sentence that nothing is being checked until it is fixed.",
        db_path.display()
    );
    let sentence = serve::person_line::line(serve::person_line::Hold::MemoryUnreadable, serve::plan::reply_language(db_path).as_deref());
    let notice = match no_record {
        true => Some(sentence.to_string()),
        false => said_once_keyed(db_path, session_id, "memory-unreadable-person", sentence.to_string()),
    };
    Some(match (out, notice) {
        (Some(HookOutput::Context { event_name, block, verdicts }), Some(notice)) => {
            HookOutput::ContextWithNotice { event_name, block: format!("{line}\n\n{block}"), notice, verdicts }
        }
        (Some(HookOutput::Context { event_name, block, verdicts }), None) => {
            HookOutput::Context { event_name, block: format!("{line}\n\n{block}"), verdicts }
        }
        (Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts }), _) => {
            HookOutput::ContextWithNotice { event_name, block: format!("{line}\n\n{block}"), notice, verdicts }
        }
        (Some(other), _) => other,
        (None, Some(notice)) => HookOutput::ContextWithNotice { event_name: event_name.to_string(), block: line, notice, verdicts: Vec::new() },
        (None, None) => HookOutput::Context { event_name: event_name.to_string(), block: line, verdicts: Vec::new() },
    })
}
