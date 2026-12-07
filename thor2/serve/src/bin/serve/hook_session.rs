use super::*;

/// The one plain line a hook that cannot read the memory shows instead of any note: no rule or note
/// can be shown or checked while the log is unreadable, and the assistant says so to the person.
pub(crate) fn memory_unreadable_line(error: &anyhow::Error) -> String {
    format!(
        "[THOR] The memory could not be read ({error:#}), so no notes or rules are shown or checked until it can be. Tell the person in one plain sentence that the memory could not be read; nothing is needed from them."
    )
}

/// The SessionStart event: the pinned start block and what goes with it.
pub(crate) fn hook_session_start(call: HookCall, mut store: EventStore) -> Option<HookOutput> {
    let HookCall { db_path, actor, no_record, copy, remember_shown, payload, session_id, event_name, session_cwd, folder_project, .. } = call;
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

    let candidates = match serve::live::always_candidates(&store) {
        Ok(candidates) => candidates,
        Err(error) => {
            return Some(HookOutput::Context { event_name, block: memory_unreadable_line(&error), verdicts: Vec::new() });
        }
    };
    // A headless session (`claude -p`) is not served what is written for
    // the owner's interactive chat (`session_start::INTERACTIVE_ONLY_TAG`).
    let kind = session_kind(&payload);
    let (items, left_out) = session_start::split_for_session_start(
        session_start::select(&candidates, folder_project.as_deref()),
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
            if let Err(error) = serve::eval_session::refresh_old_anchor_full_points(&mut store, project) {
                eprintln!("[THOR] the old open points could not be checked: the log cannot be read ({error})");
            }
        }
    }
    // Every line besides the standing rules (compaction reminder, registration
    // notice, open points, copy line, missing program, work folders, copy down):
    // built by `session_start::start_extras`, which doctor calls too.
    let extras_started = std::time::Instant::now();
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
    // A file of the repo root that differs from the shared tool it is a copy of is named, within what is left of the
    // folder read limit: a share that is switched off was already waited for once and leaves nothing.
    if !kind.headless && !payload_is_from_a_subagent(&payload) && !copy {
        let repo = session_cwd.as_deref().map(Path::new).and_then(|cwd| model::checkout::linked_worktree_root(cwd).or_else(|| model::checkout::git_root(cwd)));
        if let Some(repo) = repo {
            let left = serve::work_folders::HOOK_READ_LIMIT.saturating_sub(extras_started.elapsed());
            extras.extend(serve::work_folders::outdated_copy_lines(db_path, &repo, left, serve::work_folders::COMPARE));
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
    if !no_record && !copy {
        serve::pin_sync::record_start(db_path, &session_id, &items);
        serve::instruction_sync::record_start(db_path, &session_id, session_cwd.as_deref().map(Path::new));
    }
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
    let for_assistant = decay_notice(&store, db_path, session_cwd.as_deref());
    Some(decay_output(event_name, block, for_assistant, serve::plan::reply_language(db_path).as_deref()))
}

/// What a prompt gets while the memory cannot be read: nothing from it, and the one plain line
/// about that, once per session (a probe that records nothing says it without remembering).
pub(crate) fn unreadable_at_prompt(db_path: &Path, session_id: &str, event_name: String, no_record: bool, error: &anyhow::Error) -> Option<HookOutput> {
    let line = memory_unreadable_line(error);
    let said = match no_record {
        true => Some(line),
        false => said_once_keyed(db_path, session_id, "memory-unreadable", line),
    };
    said.map(|block| HookOutput::Context { event_name, block, verdicts: Vec::new() })
}

/// The UserPromptSubmit event: what the memory has for the owner's typed prompt.
pub(crate) fn hook_prompt(call: HookCall, mut store: EventStore) -> Option<HookOutput> {
    let HookCall { db_path, actor, no_record, copy, remember_shown, payload, session_id, event_name, session_cwd, folder_project, session_project, .. } = call;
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
        let overflow = match serve::live::always_candidates(&store) {
            Ok(overflow) => overflow,
            Err(error) => return unreadable_at_prompt(db_path, &session_id, event_name, no_record, &error),
        };
        let (items, _) = session_start::split_for_session_start(
            session_start::select_overflow(&overflow, folder_project.as_deref()),
            session_kind(&payload).headless,
        );
        let fresh = serve::repeat::unseen(db_path, &reader, &items);
        let rendered = session_start::render_within(&fresh, model::item::HOOK_OUTPUT_LIMIT_BYTES);
        let handed_by_overflow: Vec<String> = rendered.as_ref().map(|r| r.shown.clone()).unwrap_or_default();
        let eval_note = match rendered {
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
        };
        // A pinned note that changed while this session ran is handed over now, once.
        let sync = !no_record && !copy && !payload_is_from_a_subagent(&payload);
        let changed = sync
            .then(|| {
                let current = serve::pin_sync::current(&overflow, folder_project.as_deref(), session_kind(&payload).headless);
                serve::pin_sync::at_prompt(db_path, &session_id, &current, &handed_by_overflow)
            })
            .flatten();
        // An instruction file (CLAUDE.md and the like) that changed while this session ran is handed over now, once.
        let eval_note = match sync.then(|| serve::instruction_sync::at_prompt(db_path, &session_id, session_cwd.as_deref().map(Path::new))).flatten() {
            Some(files) => match eval_note {
                Some(note) => Some(format!("{note}

{files}")),
                None => Some(files),
            },
            None => eval_note,
        };
        match changed {
            Some(handover) => {
                if !handover.shown.is_empty() {
                    deliver::record_delivery_with_trigger(
                        &mut store,
                        &session_id,
                        &session_id,
                        actor,
                        &time::now_iso8601(),
                        &handover.shown,
                        Some("pin changed"),
                    );
                }
                match eval_note {
                    Some(note) => Some(format!("{note}\n\n{}", handover.text)),
                    None => Some(handover.text),
                }
            }
            None => eval_note,
        }
    };
    serve::trace::point("prompt: before every note is read");
    let candidates = match serve::live::live_items(&store) {
        Ok(candidates) => candidates,
        Err(error) => return unreadable_at_prompt(db_path, &session_id, event_name, no_record, &error),
    };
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
