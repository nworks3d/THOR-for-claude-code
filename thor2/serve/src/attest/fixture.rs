//! TEST SUPPORT, shared by every crate that needs a refusal to count: writes
//! Claude Code transcript fixtures in the order a real session writes them
//! And the whole chain a counting
//! refusal needs. Writes only under the folder it is given.

use super::*;

/// The project folder name fixtures write under (any name works: the
/// reader walks every folder under the root).
pub const PROJECT_FOLDER: &str = "C--work-fixture";

/// A transcript file being written, line by line. Every line carries a
/// `timestamp`, as Claude Code writes one on each: the time set with
/// `at`, else the moment the line is added.
pub struct Transcript {
    path: PathBuf,
    session: String,
    lines: Vec<String>,
    next: usize,
    at: Option<String>,
}

/// The main transcript of `session` under `root`.
pub fn main_transcript(root: &Path, session: &str) -> Transcript {
    let path = root.join(PROJECT_FOLDER).join(format!("{session}.jsonl"));
    Transcript { path, session: session.to_string(), lines: Vec::new(), next: 0, at: None }
}

/// A subagent's transcript of `session` under `root` (an Agent-tool
/// subagent's layout; a workflow agent's sits one folder deeper, and the
/// reader finds both).
pub fn subagent_transcript(root: &Path, session: &str, agent: &str) -> Transcript {
    let path = root.join(PROJECT_FOLDER).join(session).join("subagents").join(format!("agent-{agent}.jsonl"));
    Transcript { path, session: session.to_string(), lines: Vec::new(), next: 0, at: None }
}

/// `minutes` of work in the folder `cwd` as `session`'s main transcript
/// under `root` holds it: a
/// typed prompt at `from_unix`, then one assistant line a minute up to
/// `from_unix + minutes * 60`, each with its `timestamp` and `cwd`, the
/// way Claude Code stamps every line. Appends; returns the file.
pub fn work_in(root: &Path, session: &str, cwd: &Path, from_unix: i64, minutes: i64) -> PathBuf {
    let mut transcript = main_transcript(root, session);
    let line = |kind: &str, content: Value, at: i64| {
        serde_json::json!({
            "type": kind,
            "message": {"role": kind, "content": content},
            "sessionId": session,
            "cwd": cwd.to_string_lossy(),
            "timestamp": crate::time::iso8601_from_unix(at),
        })
        .to_string()
    };
    transcript.raw(&line("user", Value::String("fixture prompt: carry on with the work".to_string()), from_unix));
    for m in 1..=minutes {
        let at = from_unix + m * 60;
        transcript.raw(&line("assistant", serde_json::json!([{"type": "text", "text": "working"}]), at));
    }
    transcript.write()
}

impl Transcript {
    fn uuid(&mut self) -> String {
        self.next += 1;
        format!("00000000-0000-4000-8000-{:012x}", self.next)
    }

    fn push(&mut self, mut line: Value) {
        line["uuid"] = Value::String(self.uuid());
        line["sessionId"] = Value::String(self.session.clone());
        let at = self.at.clone().unwrap_or_else(crate::time::now_iso8601);
        line["timestamp"] = Value::String(at);
        self.lines.push(line.to_string());
    }

    /// The copy of a tool call Claude Code keeps of what it sent to the API, in the shape
    /// it really has on disk: type
    /// `api-request-blob`, a `hash`, the session id and the message - and NO `uuid` and no
    /// `timestamp`, which every other line has.
    pub fn api_request_copy(&mut self, id: &str, tool: &str, input: &Value) -> &mut Self {
        let line = serde_json::json!({
            "type": "api-request-blob",
            "hash": format!("{:064x}", self.lines.len()),
            "sessionId": self.session,
            "message": {"role": "assistant", "content": [
                {"type": "tool_use", "id": id, "name": tool, "input": input}
            ]}
        });
        self.lines.push(line.to_string());
        self
    }

    /// Stamp every line added from here on with `timestamp`.
    pub fn at(&mut self, timestamp: &str) -> &mut Self {
        self.at = Some(timestamp.to_string());
        self
    }

    /// A Stop hook's block, as Claude Code records it (the
    /// build, answer 8): the feedback line, then the hook_blocking_error
    /// attachment carrying the reason.
    pub fn stop_block(&mut self, reason: &str) -> &mut Self {
        self.push(serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": format!("Stop hook feedback:
{reason}")}
        }));
        self.push(serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_blocking_error", "hookName": "Stop", "hookEvent": "Stop",
                           "toolUseID": "00000000-0000-4000-9000-000000000001",
                           "blockingError": {"blockingError": reason, "command": "serve hook"}}
        }));
        self
    }

    /// A UserPromptSubmit hook's additional context, as Claude Code
    /// records it.
    pub fn prompt_context(&mut self, context: &str) -> &mut Self {
        self.push(serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_additional_context", "content": [context], "hookName": "UserPromptSubmit",
                           "toolUseID": "hook-00000000-0000-4000-9000-000000000002", "hookEvent": "UserPromptSubmit"}
        }));
        self
    }

    /// A raw line, exactly as given - for a transcript in a shape THOR
    /// does not know.
    pub fn raw(&mut self, line: &str) -> &mut Self {
        self.lines.push(line.to_string());
        self
    }

    fn tool_use(&mut self, id: &str, tool: &str, input: &Value) {
        self.push(serde_json::json!({
            "type": "assistant",
            "message": {"role": "assistant", "content": [
                {"type": "tool_use", "id": id, "name": tool, "input": input}
            ]}
        }));
    }

    /// A call THOR's hook blocked: the tool_use, then the error result
    /// "PreToolUse:<tool> hook error: <reason>" - and nothing between
    /// them (a block leaves no hook attachment).
    pub fn block(&mut self, id: &str, tool: &str, input: &Value, reason: &str) -> &mut Self {
        self.tool_use(id, tool, input);
        self.push(serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": [
                {"type": "tool_result", "content": format!("PreToolUse:{tool} hook error: {reason}"),
                 "is_error": true, "tool_use_id": id}
            ]}
        }));
        self
    }

    /// A call that was let through: the tool_use, then its hook
    /// attachments (success, then the additional context), then its
    /// result.
    pub fn let_through(&mut self, id: &str, tool: &str, input: &Value, context: &str, result: &str) -> &mut Self {
        self.tool_use(id, tool, input);
        self.hook_context(id, tool, context).result(id, result)
    }

    /// The call's tool_use line alone: what is on disk while it runs.
    pub fn call(&mut self, id: &str, tool: &str, input: &Value) -> &mut Self {
        self.tool_use(id, tool, input);
        self
    }

    /// The PreToolUse hook's two attachments for call `id` it let
    /// through, written after the tool finished (
    /// answer 5): success with its stdout, then the additional context.
    pub fn hook_context(&mut self, id: &str, tool: &str, context: &str) -> &mut Self {
        self.push(serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_success", "hookName": format!("PreToolUse:{tool}"), "toolUseID": id,
                           "hookEvent": "PreToolUse", "content": "", "stdout": context}
        }));
        self.push(serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_additional_context", "content": [context], "hookName": format!("PreToolUse:{tool}"),
                           "toolUseID": id, "hookEvent": "PreToolUse"}
        }));
        self
    }

    /// An error result of call `id`, as Claude Code saves one (`is_error` set).
    pub fn error_result(&mut self, id: &str, text: &str) -> &mut Self {
        self.push(serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": [
                {"tool_use_id": id, "type": "tool_result", "is_error": true, "content": text}
            ]}
        }));
        self
    }

    /// The result of call `id`.
    pub fn result(&mut self, id: &str, text: &str) -> &mut Self {
        self.push(serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": [
                {"tool_use_id": id, "type": "tool_result", "content": [{"type": "text", "text": text}]}
            ]}
        }));
        self
    }

    /// Append the lines to the file (creating its folders), and return
    /// its path.
    pub fn write(&mut self) -> PathBuf {
        use std::io::Write;
        std::fs::create_dir_all(self.path.parent().expect("a transcript sits in a folder")).expect("fixture folder");
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).expect("fixture file");
        for line in self.lines.drain(..) {
            writeln!(file, "{line}").expect("fixture line");
        }
        self.path.clone()
    }
}

/// The hook's own wording of a refusal naming `rule_id`.
pub fn block_reason(rule_id: &str, what: &str) -> String {
    format!("[THOR] rule {rule_id} forbids this text (\"fixture rule\"); found in what is about to be written: \"{what}\"")
}

/// A refusal that counts, end to end: `session` is served `rule_id`
/// once, the hook refuses call `tool_use_id` (`tool`, `input`) filed
/// under `target`, the session's transcript under `root` holds the call
/// and its block, and the verification is recorded as a Stop would.
/// Returns the refusal's log seq.
// Each argument is a different input of one operation, passed as they are by its 16 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn field_refusal(
    store: &mut EventStore,
    root: &Path,
    session: &str,
    rule_id: &str,
    tool_use_id: &str,
    tool: &str,
    input: Value,
    target: &str,
) -> i64 {
    crate::deliver::record_delivery_with_trigger(
        store,
        session,
        session,
        ASSISTANT_DELIVERY_ACTOR,
        "2026-09-28T00:00:00Z",
        &[rule_id.to_string()],
        Some(target),
    );
    crate::deliver::record_gate_outcome(store, &crate::deliver::GateOutcome { session_id: session, lineage_id: session, actor: ASSISTANT_DELIVERY_ACTOR, at: "2026-09-28T00:00:01Z", refused: true, entity_id: rule_id, target, tool_use_id: Some(tool_use_id) });
    let seq = store.get_events_by_entity(rule_id).expect("fixture log").last().expect("the refusal").seq;
    main_transcript(root, session).block(tool_use_id, tool, &input, &block_reason(rule_id, target)).write();
    record_refusal_verifications_in(store, session, Some(root));
    seq
}

/// A UUID-shaped session id for fixtures that need a transcript.
pub const SESSION: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";

/// A call's `_meta` naming tool call `tool_use_id`.
pub fn meta(tool_use_id: &str) -> serde_json::Map<String, Value> {
    let mut meta = serde_json::Map::new();
    meta.insert(META_TOOL_USE_ID.to_string(), Value::String(tool_use_id.to_string()));
    meta
}

/// A verdict made through THOR's `mark` tool exactly as Claude Code
/// makes it - the tool_use line, the stamped write, the hook's marker,
/// the result naming its seq - in `session`'s transcript under `root`,
/// NOT yet verified (no Stop has run). Returns the verdict's log seq.
pub fn attested_mark_unverified(
    store: &mut EventStore,
    root: &Path,
    session: &str,
    id: &str,
    noise: bool,
    tool_use_id: &str,
) -> i64 {
    let tool = "mcp__thor__mark";
    let args = if noise { serde_json::json!({"id": id, "noise": true}) } else { serde_json::json!({"id": id}) };
    let mut transcript = main_transcript(root, session);
    transcript.call(tool_use_id, tool, &args).write();
    let att = att_for_call(&meta(tool_use_id), Some(session), &args, "mark", Some(root));
    let now = "2026-09-28T00:00:02Z";
    let event = if noise {
        crate::mark::record_noise(store, session, "mcp", "mcp", now, id, Some(&att))
    } else {
        crate::mark::record_useful(store, session, "mcp", "mcp", now, id, Some(&att))
    }
    .expect("fixture verdict");
    let marker = write_marker(tool, Some(tool_use_id), Some(&args)).expect("a THOR write");
    transcript.hook_context(tool_use_id, tool, &marker).result(tool_use_id, &format!("marked: {id} (event seq {})", event.seq));
    transcript.write();
    event.seq
}

/// `attested_mark_unverified`, then the session's Stop that verifies it.
pub fn attested_mark(store: &mut EventStore, root: &Path, session: &str, id: &str, noise: bool, tool_use_id: &str) -> i64 {
    let seq = attested_mark_unverified(store, root, session, id, noise, tool_use_id);
    record_write_verifications_in(store, session, Some(root));
    seq
}

/// A QUIET EVALUATION START of `project` by `session`, right now: the
/// start record with the judgement list the log really gives
/// (`model::store::frozen_now`), then the batch record of a machine pass
/// that left nothing for the agent. For a fixture that needs a report ON
/// FILE and is not about the machine pass (`eval_session::start` runs the
/// real one). The evaluation already open is returned untouched.
pub fn quiet_start(store: &mut EventStore, session: &str, project: &str) -> model::store::EvaluationStart {
    quiet_start_at(store, session, project, crate::time::now_unix())
}

/// `quiet_start`, started at unix time `started_unix` as far as the start
/// record tells - an evaluation that has been running for a while.
pub fn quiet_start_at(store: &mut EventStore, session: &str, project: &str, started_unix: i64) -> model::store::EvaluationStart {
    if let Some(open) = model::store::open_evaluation_start(store, session, project) {
        return open;
    }
    let frozen = model::store::frozen_now(store, session, project, "command", started_unix).expect("fixture log");
    let item = Item {
        id: model::store::evaluation_start_id(project, frozen.started_seq),
        kind: model::item::Kind::Report,
        text: format!("fixture start note of {project}"),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![model::store::EVALUATION_START_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let actor = || SystemActor::new(model::store::EVAL_MACHINE_ACTOR);
    let start = model::store::record_evaluation_start(store, actor(), &item, &frozen).expect("fixture start record");
    model::store::record_evaluation_batch(
        store,
        actor(),
        &start,
        "fixture start note, decided",
        vec![],
        0,
        vec![],
        model::store::MachinePass::default(),
    )
    .expect("fixture batch record")
}

/// AN EVALUATION START THAT HANDS THE LIVE BATCH TO THE AGENT, for a
/// fixture about the filing gate itself: `session` starts evaluating
/// `project` right now, and the batch record freezes what
/// `model::store::evaluation_teeth_batch` owes at that moment - every
/// rule on it handed to the agent - as THOR's machine pass would when it
/// can decide none of them. The real pass lives in `eval_session::start`.
pub fn live_batch_start(store: &mut EventStore, session: &str, project: &str) -> model::store::EvaluationStart {
    let live = model::store::evaluation_teeth_batch(store, Some(project)).expect("fixture log");
    let frozen = model::store::frozen_now(store, session, project, "command", crate::time::now_unix()).expect("fixture log");
    let item = Item {
        id: model::store::evaluation_start_id(project, frozen.started_seq),
        kind: model::item::Kind::Report,
        text: format!("fixture start note of {project}"),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec![model::store::EVALUATION_START_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let actor = || SystemActor::new(model::store::EVAL_MACHINE_ACTOR);
    let start = model::store::record_evaluation_start(store, actor(), &item, &frozen).expect("fixture start record");
    let items: Vec<model::store::MachineItem> = live
        .owed_now
        .iter()
        .chain(&live.owed_later)
        .map(|(id, why)| model::store::MachineItem {
            id: id.clone(),
            outcome: model::store::MachineOutcome::NeedsAgent,
            detail: why.clone(),
            call: None,
            blocker: None,
            seq: None,
        })
        .collect();
    let machine = model::store::MachinePass { needs_agent: items.len(), items, ..model::store::MachinePass::default() };
    let batch = live.owed_now.iter().map(|(id, _)| id.clone()).collect();
    model::store::record_evaluation_batch(store, actor(), &start, "fixture start note, decided", batch, live.owed_later.len(), vec![], machine)
        .expect("fixture batch record")
}

/// Close every other session's open evaluation of `project` as
/// superseded by `session`, the way a start finds one whose session went
/// quiet - for a
/// fixture about what one start leaves the next, not about two at once.
pub fn supersede_others(store: &mut EventStore, session: &str, project: &str) {
    let now = crate::time::now_unix();
    for other in model::store::open_evaluation_starts_of_project(store, project, now) {
        if other.frozen.session == session {
            continue;
        }
        let superseded = model::store::FrozenSuperseded { by_session: session.to_string(), at_seq: 0, idle_minutes: None };
        let actor = SystemActor::new(model::store::EVAL_MACHINE_ACTOR);
        model::store::record_evaluation_superseded(store, actor, &other, &superseded).expect("fixture: superseded");
    }
}

/// Record every write of `session` that has no recorded verification yet
/// as an attested THOR call of it - what the Stop of a session whose
/// transcript holds every one of its calls records. For a fixture whose
/// transcript lines are not the point. Returns how many it recorded.
pub fn attest_every_write(store: &mut EventStore, session: &str) -> usize {
    let writes = store.events_of_kinds_in_session(model::store::ATTESTED_WRITE_KINDS, session).expect("fixture log");
    let records = store.events_of_kinds_in_session(&[EventKind::GateStoodAside], session).expect("fixture log");
    let done = model::store::recorded_write_verdicts(&records);
    let mut recorded = 0;
    for event in writes.iter().filter(|e| !done.contains_key(&e.seq)) {
        let actor = SystemActor::new(ATTESTER_ACTOR);
        let why = "fixture: the session's transcript holds the call";
        if let Ok(Some(_)) = model::store::record_write_verification(store, session, actor, &model::store::WriteCheck { entity_id: &event.entity_id, event_seq: event.seq, attested: true, agent_id: None, why }) {
            recorded += 1;
        }
    }
    recorded
}

/// The arguments of the `remember` call that files `report`.
pub fn filing_args(report: &Item) -> Value {
    serde_json::json!({
        "id": report.id,
        "kind": "report",
        "project": report.project,
        "tags": report.tags,
        "text": report.text,
    })
}

/// AN EVALUATION REPORT FILED THE WAY CLAUDE CODE FILES ONE:
/// through THOR's `remember` tool, called by `session` as tool call
/// `tool_use_id`, for the evaluation `session` has open of the report's
/// project (a quiet one is started when it has none, `quiet_start`). The
/// session's transcript under `root` gets the lines in the order Claude
/// Code writes them: the tool_use first, then - once the write landed -
/// the hook's marker and the result naming its seq. The store's own
/// answer comes back, so a fixture can also pin a refusal. NOT yet
/// verified: no Stop has run (`attested_filing` adds it).
///
/// The start note of the evaluation it files for is in the transcript
/// first, as the context of the owner's typed command (the Stop-time
/// validator looks for it); `filing_without_the_start_note`
/// leaves it out.
pub fn attested_filing_unverified(
    store: &mut EventStore,
    root: &Path,
    session: &str,
    report: &Item,
    tool_use_id: &str,
) -> Result<Event, model::store::WriteError> {
    filing_through_remember(store, root, session, report, tool_use_id, true, None)
}

/// `attested_filing_unverified` whose transcript lines carry the
/// timestamp `at` - a filing made at that moment, as far as the
/// transcript tells (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn attested_filing_unverified_at(
    store: &mut EventStore,
    root: &Path,
    session: &str,
    report: &Item,
    tool_use_id: &str,
    at: &str,
) -> Result<Event, model::store::WriteError> {
    filing_through_remember(store, root, session, report, tool_use_id, true, Some(at))
}

/// `attested_filing_unverified` whose session was never shown the start
/// note of its evaluation: no Stop ask, typed command or skill call of it
/// is in the transcript.
pub fn filing_without_the_start_note(
    store: &mut EventStore,
    root: &Path,
    session: &str,
    report: &Item,
    tool_use_id: &str,
) -> Result<Event, model::store::WriteError> {
    filing_through_remember(store, root, session, report, tool_use_id, false, None)
}

fn filing_through_remember(
    store: &mut EventStore,
    root: &Path,
    session: &str,
    report: &Item,
    tool_use_id: &str,
    show_start_note: bool,
    at: Option<&str>,
) -> Result<Event, model::store::WriteError> {
    let project = report.project.clone().expect("an evaluation report names its project");
    let start = quiet_start(store, session, &project);
    let tool = "mcp__thor__remember";
    let args = filing_args(report);
    let mut transcript = main_transcript(root, session);
    if let Some(at) = at {
        transcript.at(at);
    }
    if show_start_note {
        transcript.prompt_context(&crate::eval_session::start_note(&start));
    }
    transcript.call(tool_use_id, tool, &args).write();
    let att = att_for_call(&meta(tool_use_id), Some(session), &args, "remember", Some(root));
    let ctx = model::store::FilingContext::new(att.inflight.as_deref().unwrap_or_default(), start);
    let event = model::store::declare_scoped(store, session, "mcp", "mcp", report, ctx.as_ref(), Some(&att))?;
    let marker = write_marker(tool, Some(tool_use_id), Some(&args)).expect("a THOR write");
    transcript.hook_context(tool_use_id, tool, &marker).result(
        tool_use_id,
        &format!("stored '{}' (Report, event seq {})", report.id, event.seq),
    );
    transcript.write();
    Ok(event)
}

/// `attested_filing_unverified`, then the session's Stop that verifies
/// the filing call (`record_write_verifications_in`).
pub fn attested_filing(
    store: &mut EventStore,
    root: &Path,
    session: &str,
    report: &Item,
    tool_use_id: &str,
) -> Result<Event, model::store::WriteError> {
    let event = attested_filing_unverified(store, root, session, report, tool_use_id)?;
    record_write_verifications_in(store, session, Some(root));
    Ok(event)
}
