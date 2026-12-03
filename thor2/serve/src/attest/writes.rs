//! Was a write call of the memory tools really made: the marker a write carries, the check of one call,
//! and the verdicts recorded for it.

use super::*;

// ---------------------------------------------------------- writes

/// The THOR tools that write: the suffix after the last `__` of an MCP tool
/// name. The PreToolUse hook marks every call of one it lets through.
pub const WRITE_TOOLS: &[&str] = &["remember", "revise", "retract", "mark", "pin", "unpin", "resolve"];

/// The `_meta` key Claude Code puts the calling tool_use id under (
/// the build, answer 1).
pub const META_TOOL_USE_ID: &str = "claudecode/toolUseId";

/// The words of THOR's PreToolUse marker for a write it lets through.
pub const WRITE_MARKER_WORDS: &str = "write attested:";

/// The THOR write tool `tool_name` calls (`mcp__<server>__<tool>`), if any.
pub fn write_tool(tool_name: &str) -> Option<&str> {
    let (server, tool) = tool_name.rsplit_once("__")?;
    (server.starts_with("mcp__") && WRITE_TOOLS.contains(&tool)).then_some(tool)
}

/// "write attested: <id> <first 16 hex of the argument digest>".
fn marker_words(tool_use_id: &str, digest: &str) -> String {
    format!("{WRITE_MARKER_WORDS} {tool_use_id} {}", digest.get(..16).unwrap_or(digest))
}

/// The line the PreToolUse hook appends to its additionalContext for a THOR
/// write it lets through: "[THOR] write attested: <tool_use_id> <16 hex>".
/// `None` for any other tool, and for a call with no tool_use id.
pub fn write_marker(tool_name: &str, tool_use_id: Option<&str>, tool_input: Option<&Value>) -> Option<String> {
    write_tool(tool_name)?;
    let id = tool_use_id.filter(|id| !id.is_empty())?;
    let empty = Value::Object(Default::default());
    let digest = model::store::args_digest(tool_input.unwrap_or(&empty));
    Some(format!("[THOR] {}", marker_words(id, &digest)))
}

/// What the writer saw of the call while it ran (see this module's doc).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InFlight {
    Seen,
    Unseen,
    SideDoor(String),
}

/// The writer's check (K21): SideDoor only on positive evidence, Unseen when
/// the call's tool_use line is not on disk (yet), Seen when it is there under
/// this tool with these arguments. `meta` is the call's `_meta` object,
/// `env_session` the server's `CLAUDE_CODE_SESSION_ID`, `args` the call's
/// arguments exactly as they arrived, `tool` the THOR tool being called.
pub fn check_call_in_flight(
    meta: &serde_json::Map<String, Value>,
    env_session: Option<&str>,
    args: &Value,
    tool: &str,
    root: Option<&Path>,
) -> InFlight {
    let Some(id) = meta.get(META_TOOL_USE_ID).and_then(|v| v.as_str()).filter(|id| !id.is_empty()) else {
        return InFlight::SideDoor("no toolUseId in the call's _meta".to_string());
    };
    let Some(session) = env_session.filter(|s| !s.trim().is_empty()) else {
        return InFlight::SideDoor("no CLAUDE_CODE_SESSION_ID in the server's environment".to_string());
    };
    let Some(root) = root else { return InFlight::Unseen };
    // A CALL IN FLIGHT WAS WRITTEN DOWN MOMENTS AGO. Its line is at
    // the end of a file that was just written, so only the files written in the last ten
    // minutes are read, and only their last part. Reading every file of the session whole at every write, inside the
    // store's lock, would cost hundreds of files and over a gigabyte in a long
    // conversation. A call that is not found this way is `Unseen`, as when it is not on disk
    // yet; the end of the turn reads everything and has the last word either way.
    let files = written_within(session_transcripts(root, session), IN_FLIGHT_WINDOW);
    let ids: HashSet<&str> = [id].into_iter().collect();
    let found = found_of(scan_from(&files, &ids, |line| line.contains(id), Some(TRANSCRIPT_TAIL_BYTES)).remove(id));
    match found {
        Found::Nothing => InFlight::Unseen,
        Found::Conflicting => {
            InFlight::SideDoor(format!("the transcript of session {session} holds two different tool calls under {id}"))
        }
        Found::Call(call) if write_tool(&call.name) != Some(tool) => {
            InFlight::SideDoor(format!("{id} is a {} call, not mcp__thor__{tool}", call.name))
        }
        Found::Call(call) if !input_matches_digest(&call.input, &model::store::args_digest(args)) => {
            InFlight::SideDoor(format!("the arguments differ from the ones Claude Code sent for {id}"))
        }
        Found::Call(_) => InFlight::Seen,
    }
}

/// How long ago a file may have been written to still hold a call that is in flight.
const IN_FLIGHT_WINDOW: std::time::Duration = std::time::Duration::from_secs(600);

/// The files of `files` written within `window` (one whose time cannot be read is kept).
fn written_within(files: Vec<PathBuf>, window: std::time::Duration) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|file| {
            let age = std::fs::metadata(file).and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok());
            age.is_none_or(|age| age <= window)
        })
        .collect()
}

/// The stamp a write through the tool server carries: the call's tool_use id
/// and argument digest, the server's session hint, and `check_call_in_flight`'s
/// answer against the transcripts under `root`.
pub fn att_for_call(
    meta: &serde_json::Map<String, Value>,
    env_session: Option<&str>,
    args: &Value,
    tool: &str,
    root: Option<&Path>,
) -> Att {
    let (inflight, side_door) = match check_call_in_flight(meta, env_session, args, tool, root) {
        InFlight::Seen => (model::store::INFLIGHT_SEEN, None),
        InFlight::Unseen => (model::store::INFLIGHT_UNSEEN, None),
        InFlight::SideDoor(why) => (model::store::INFLIGHT_SIDE_DOOR, Some(why)),
    };
    Att {
        tool_use_id: meta.get(META_TOOL_USE_ID).and_then(|v| v.as_str()).filter(|id| !id.is_empty()).map(str::to_string),
        args_sha256: model::store::args_digest(args),
        session_hint: env_session.filter(|s| !s.trim().is_empty()).map(str::to_string),
        inflight: Some(inflight.to_string()),
        side_door,
        unpin: None,
    }
}

/// The reader's answer for one write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteAttestation {
    /// Made through a THOR call of `session` (by subagent `agent_id`, when one
    /// made it), found in `file`.
    Attested { session: String, agent_id: Option<String>, file: PathBuf },
    Unattested(String),
}

/// The THOR tools that append an event of `kind`.
fn tools_for(kind: EventKind) -> &'static [&'static str] {
    match kind {
        EventKind::FactCreated => &["remember"],
        EventKind::FactRevised => &["revise", "pin", "unpin"],
        EventKind::FactRetracted => &["retract"],
        EventKind::FactResolved => &["resolve"],
        EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise => &["mark"],
        _ => &[],
    }
}

/// What `verify_write` knows about a write before it reads any transcript:
/// the tool call id and argument digest its stamp claims.
pub(crate) struct Claim {
    pub(crate) tool_use_id: String,
    pub(crate) digest: String,
}

/// The parts of `verify_write` that need no transcript. `Err` is final.
pub(crate) fn claim_of(event: &Event) -> Result<Claim, String> {
    if tools_for(event.kind).is_empty() {
        return Err(format!("log seq {} is not a write a THOR tool makes", event.seq));
    }
    let Some(att) = model::store::att_of(&event.body) else {
        return Err("it carries no stamp of THOR's tool server - it was written by another program (the command line, a \
                    repair tool or an older build)"
            .to_string());
    };
    let Some(tool_use_id) = att.tool_use_id.filter(|id| !id.is_empty()) else {
        return Err("no toolUseId in the call's _meta".to_string());
    };
    if !is_uuid_shaped(&event.session_id) {
        return Err(format!("session '{}' is not a Claude Code session id", event.session_id));
    }
    Ok(Claim { tool_use_id, digest: att.args_sha256 })
}

/// Whether `text` names exactly `event seq <seq>` (not a longer number).
pub(crate) fn names_seq(text: &str, seq: i64) -> bool {
    let needle = format!("event seq {seq}");
    text.match_indices(&needle)
        .any(|(at, _)| !text[at + needle.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

/// The lines of a file as text, each with the number of bytes it took in the file (its line end
/// included). A line that is not valid UTF-8 is read with its bad bytes replaced; it never ends
/// the file. `BufRead::lines` stops at such a line, and every tool call after it then read as
/// "not in the transcript", an answer that is recorded for good.
pub(crate) fn text_lines_with_len<R: std::io::BufRead>(reader: R) -> impl Iterator<Item = (String, u64)> {
    reader.split(b'\n').map_while(Result::ok).map(|mut bytes| {
        let len = bytes.len() as u64 + 1;
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
        let line = String::from_utf8(bytes).unwrap_or_else(|bad| String::from_utf8_lossy(bad.as_bytes()).into_owned());
        (line, len)
    })
}

/// `text_lines_with_len` without the lengths.
pub(crate) fn text_lines<R: std::io::BufRead>(reader: R) -> impl Iterator<Item = String> {
    text_lines_with_len(reader).map(|(line, _)| line)
}

/// What Claude Code itself saves as the result of a tool call the person stopped while it ran.
const CUT_OFF_WORDS: [&str; 2] = ["The user doesn't want to proceed with this tool use", "[Request interrupted by user"];

/// Judge one write against what the transcript holds for its call. `None`
/// while the call has no result yet (it is still running).
fn judge_write(event: &Event, claim: &Claim, found: Found) -> Option<WriteAttestation> {
    let session = &event.session_id;
    let id = &claim.tool_use_id;
    let no = |why: String| Some(WriteAttestation::Unattested(why));
    let call = match found {
        Found::Nothing => return no(format!("{id} is not a tool call in session {session}'s transcript")),
        Found::Conflicting => {
            return no(format!("the transcript of session {session} holds two different tool calls under {id}"))
        }
        Found::Call(call) => call,
    };
    let tools = tools_for(event.kind);
    if !write_tool(&call.name).is_some_and(|tool| tools.contains(&tool)) {
        let wanted: Vec<String> = tools.iter().map(|t| format!("mcp__thor__{t}")).collect();
        return no(format!("{id} is a {} call, not {}", call.name, wanted.join(" or ")));
    }
    if !input_matches_digest(&call.input, &claim.digest) {
        return no("the arguments differ from the ones Claude Code sent".to_string());
    }
    if call.results.is_empty() {
        return None;
    }
    // CUT OFF BY THE OWNER: he stopped the call while it ran. Claude Code
    // then saves its own rejection text as the result and no hook line at all, while THOR's tool
    // server had already made the write. The call stands in the transcript with exactly these
    // arguments, so it is the session's own call and no side door: counting it as one would void a
    // whole evaluation. Only Claude Code's own wording counts; a result
    // with any other text is judged normally.
    if call.results.iter().all(|(is_error, text)| *is_error && CUT_OFF_WORDS.iter().any(|words| text.contains(words))) {
        return Some(WriteAttestation::Attested { session: session.clone(), agent_id: call.agent_id, file: call.file });
    }
    let marker = marker_words(id, &claim.digest);
    if !call.markers.iter().any(|m| m.contains(&marker)) {
        return no(format!(
            "the transcript holds no THOR hook marker for {id} - the call never passed THOR's PreToolUse hook"
        ));
    }
    if !call.results.iter().any(|(is_error, text)| !is_error && names_seq(text, event.seq)) {
        return no(format!("the result of {id} names no 'event seq {}' - it is not the call that made this write", event.seq));
    }
    Some(WriteAttestation::Attested { session: session.clone(), agent_id: call.agent_id, file: call.file })
}

/// THE READER (K21): whether write `event` was made through an attested THOR
/// call of its session, against the transcripts under `root` - see this
/// module's doc comment for the three lines it demands. `None` when it cannot
/// be decided yet: no transcript of the session on this machine, or the call
/// has no result yet. Every other answer is final and is what gets recorded.
pub fn verify_write(event: &Event, root: Option<&Path>) -> Option<WriteAttestation> {
    let claim = match claim_of(event) {
        Ok(claim) => claim,
        Err(why) => return Some(WriteAttestation::Unattested(why)),
    };
    let files = session_transcripts(root?, &event.session_id);
    if files.is_empty() {
        return None;
    }
    let found = find_call(&files, &claim.tool_use_id);
    judge_write(event, &claim, found)
}

/// Verify and record every write of `session` (its session column - the tool
/// server stamps each write with its session hint) that has no recorded
/// verification yet, against the transcripts under `crate::claude_dirs::projects_dir()`. Runs
/// at every Stop of the session, `stop_hook_active` or not: recording never
/// holds a turn. Returns how many were recorded.
pub fn record_write_verifications(store: &mut EventStore, session: &str) -> usize {
    record_write_verifications_in(store, session, crate::claude_dirs::projects_dir().as_deref())
}

/// `record_write_verifications` against the transcripts under `root`. Reads
/// the session's transcripts ONCE for all of its unverified writes.
pub fn record_write_verifications_in(store: &mut EventStore, session: &str, root: Option<&Path>) -> usize {
    record_writes_of(store, session, session, root, false)
}

/// FIELD TEST 5 (D5). Called when an evaluation report is being filed: attest,
/// right now, the writes of `session` whose three transcript lines are already
/// on disk (the call, THOR's hook marker, the result naming the write), so a
/// report that settles rules by writes to them does not have to end the turn
/// once just for the Stop to read the same lines. Only POSITIVE answers are
/// recorded: a call still running, or one that does not check out, is left for
/// the Stop to decide, so this can never mark a write as a side door early. A
/// verdict (a mark) is left to the Stop as before - the one turn between
/// reading an item and judging it. Returns how many it recorded.
pub fn attest_finished_writes(store: &mut EventStore, session: &str) -> usize {
    attest_finished_writes_in(store, session, crate::claude_dirs::projects_dir().as_deref())
}

/// `attest_finished_writes` against the transcripts under `root`.
pub fn attest_finished_writes_in(store: &mut EventStore, session: &str, root: Option<&Path>) -> usize {
    record_writes_of(store, session, session, root, true)
}

/// THE WRITES OF ANOTHER SESSION ON AN OPEN EVALUATION'S LISTS,
/// checked at the Stop of the evaluating `session`: for every evaluation it
/// has open, every write by another session to an item on its lists that no
/// verification covers yet is checked against THAT session's transcript, and
/// the verdict recorded under this session's name (`record_write_verification_by`).
/// An attested one is credited to that session and voids nothing; one that
/// fails, or whose session has no transcript on this machine, is a side door.
/// So a filing never waits on a session that went quiet. Returns how many it
/// recorded; a log that cannot be read is an error.
pub fn record_foreign_write_verifications(store: &mut EventStore, session: &str) -> anyhow::Result<usize> {
    record_foreign_write_verifications_in(store, session, crate::claude_dirs::projects_dir().as_deref())
}

/// `record_foreign_write_verifications` against the transcripts under `root`.
pub fn record_foreign_write_verifications_in(store: &mut EventStore, session: &str, root: Option<&Path>) -> anyhow::Result<usize> {
    let Some(root) = root else { return Ok(0) };
    let now = crate::time::now_unix();
    let mut writers: std::collections::BTreeMap<String, Vec<(String, i64)>> = std::collections::BTreeMap::new();
    for start in model::store::evaluation_starts_of_session(store, session) {
        if !model::store::evaluation_still_open(store, &start, now) {
            continue;
        }
        for (id, seq, writer) in model::store::frozen_writes_in_window(store, &start, None)?.foreign_pending {
            writers.entry(writer).or_default().push((id, seq));
        }
    }
    let mut recorded = 0;
    for (writer, writes) in writers {
        if session_transcripts(root, &writer).is_empty() {
            for (id, seq) in writes {
                let why = format!("no transcript of session {writer} is on this machine, so its call cannot be checked");
                let written = model::store::record_write_verification_by(store, session, &writer, SystemActor::new(ATTESTER_ACTOR), &model::store::WriteCheck { entity_id: &id, event_seq: seq, attested: false, agent_id: None, why: &why });
                if matches!(written, Ok(Some(_))) {
                    recorded += 1;
                }
            }
            continue;
        }
        recorded += record_writes_of(store, &writer, session, Some(root), false);
    }
    Ok(recorded)
}

/// Verify every unverified write of `session` against its transcripts under
/// `root`, recording each verdict under `recorder`'s name. With
/// `positive_only` (`attest_finished_writes`): only the attested answers are
/// recorded, and verdicts (marks) are not looked at.
fn record_writes_of(store: &mut EventStore, session: &str, recorder: &str, root: Option<&Path>, positive_only: bool) -> usize {
    if session.is_empty() {
        return 0;
    }
    let Ok(writes) = store.events_of_kinds_in_session(model::store::ATTESTED_WRITE_KINDS, session) else { return 0 };
    if writes.is_empty() {
        return 0;
    }
    let Ok(records) = store.events_of_kinds_in_session(&[EventKind::GateStoodAside], session) else { return 0 };
    let done = model::store::recorded_write_verdicts(&records);
    let pending: Vec<(Event, Result<Claim, String>)> = writes
        .into_iter()
        .filter(|e| !done.contains_key(&e.seq))
        .filter(|e| !(positive_only && matches!(e.kind, EventKind::ItemMarkedUseful | EventKind::ItemMarkedNoise)))
        // THOR's OWN WRITES (its installer's migration, its machine pass) are
        // made by no tool call, so there is nothing to attest and nothing to
        // call a side door: the actor is the stamp. Field case
        // A migration's three revises were recorded as "written
        // by another program" and read as writes that bypassed the tools.
        .filter(|e| !model::store::RESERVED_ACTORS.contains(&e.actor.as_str()))
        .map(|e| {
            let claim = claim_of(&e);
            (e, claim)
        })
        .collect();
    let ids: HashSet<&str> = pending.iter().filter_map(|(_, c)| c.as_ref().ok().map(|c| c.tool_use_id.as_str())).collect();
    let files = match (root, ids.is_empty()) {
        (Some(root), false) => session_transcripts(root, session),
        _ => Vec::new(),
    };
    // Read, never taken: two writes can claim one tool call id (a replay of a
    // real id), and each is judged against the same call.
    let found = find_calls(&files, &ids);
    let mut verdicts: Vec<(Event, WriteAttestation)> = Vec::new();
    for (event, claim) in &pending {
        let verdict = match claim {
            Err(why) => Some(WriteAttestation::Unattested(why.clone())),
            Ok(_) if files.is_empty() => None,
            Ok(claim) => judge_write(event, claim, found.get(&claim.tool_use_id).cloned().unwrap_or(Found::Nothing)),
        };
        if let Some(verdict) = verdict {
            if positive_only && !matches!(verdict, WriteAttestation::Attested { .. }) {
                continue;
            }
            verdicts.push((event.clone(), verdict));
        }
    }
    let mut recorded = 0;
    for (event, verdict) in verdicts {
        let (attested, agent_id, why) = match verdict {
            WriteAttestation::Attested { session, agent_id, file } => {
                let file = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                (true, agent_id, format!("session {session}'s transcript ({file}) holds the call, THOR's hook marker for it and its result naming event seq {}", event.seq))
            }
            WriteAttestation::Unattested(why) => (false, None, why),
        };
        let written = model::store::record_write_verification_by(store, recorder, session, SystemActor::new(ATTESTER_ACTOR), &model::store::WriteCheck { entity_id: &event.entity_id, event_seq: event.seq, attested, agent_id: agent_id.as_deref(), why: &why });
        if matches!(written, Ok(Some(_))) {
            recorded += 1;
        }
    }
    recorded
}
