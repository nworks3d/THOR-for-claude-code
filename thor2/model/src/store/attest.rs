use super::*;

/// Record the verification of the refusal at log seq `refusal_seq`, once.
/// Only THOR's attester writes this (`actor` must be `ATTESTER_ACTOR`, held as
/// a `SystemActor`); a second verification of the same refusal appends
/// nothing and returns `Ok(None)` - the first recorded verdict is the one
/// every reader uses.
pub fn record_refusal_verification(
    store: &mut EventStore,
    session_id: &str,
    actor: SystemActor,
    rule_id: &str,
    refusal_seq: i64,
    field: bool,
    why: &str,
) -> Result<Option<Event>, WriteError> {
    if actor.name() != ATTESTER_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("a refusal's verification is recorded by THOR's attester only, not by '{}'", actor.name()),
            fix: "let the Stop hook record it (serve::attest::record_refusal_verifications)".to_string(),
        }));
    }
    let name = fence(store, actor.into(), rule_id)?;
    let events = store.get_events_by_entity(rule_id).map_err(|e| WriteError::Store(e.into()))?;
    if recorded_refusal_verdicts(&events).contains_key(&refusal_seq) {
        return Ok(None);
    }
    let body = serde_json::json!({ "refusal_seq": refusal_seq, "field": field, "why": why }).to_string();
    store
        .append_event(session_id, session_id, name, EventKind::GateStoodAside, rule_id, None, &body)
        .map(Some)
        .map_err(WriteError::Store)
}

/// REFUSED-WRITE TELEMETRY: a write THOR's trial refused, as one
/// `GateRefused` by `TEETH_WRITE_ACTOR` on the rule's own id - body `{id,
/// code, forcing, text_sha}`. No new event kind (an older binary still reads
/// the log), head-neutral (a `GateRefused` never writes the item), never field
/// evidence (the actor is not the hook), and the trial reads it back for
/// A real call made after an id's first refused write never stops a
/// derived tooth from forcing. `text_sha` is a hash of the refused text, so
/// doctor can say "refused, then stored as a note that no longer names it"
/// without keeping the text itself.
pub fn record_refused_write(
    store: &mut EventStore,
    session_id: &str,
    actor: SystemActor,
    id: &str,
    code: &str,
    forcing: &[String],
    text: &str,
) -> Result<Event, WriteError> {
    if actor.name() != TEETH_WRITE_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("a refused write is recorded by THOR's trial only, not by '{}'", actor.name()),
            fix: "let the write tool record it (serve::teeth::record_refused_write)".to_string(),
        }));
    }
    let name = fence(store, actor.into(), id)?;
    let text_sha = thor_core::event_store::hash_event("thor-teeth-refused-text-v1", text);
    let body = serde_json::json!({ "id": id, "code": code, "forcing": forcing, "text_sha": text_sha }).to_string();
    store
        .append_event(session_id, session_id, name, EventKind::GateRefused, id, None, &body)
        .map_err(WriteError::Store)
}

/// Every recorded refusal verification in `events`: refusal seq ->
/// why). The first verdict recorded for a refusal is the one that counts; a
/// later one never overrides it. Only events by `ATTESTER_ACTOR` are read.
pub fn recorded_refusal_verdicts(events: &[Event]) -> HashMap<i64, (bool, String)> {
    let mut out: HashMap<i64, (bool, String)> = HashMap::new();
    for e in events.iter().filter(|e| e.kind == EventKind::GateStoodAside && e.actor == ATTESTER_ACTOR) {
        let Ok(body) = serde_json::from_str::<serde_json::Value>(&e.body) else { continue };
        let (Some(seq), Some(field)) = (body.get("refusal_seq").and_then(|v| v.as_i64()), body.get("field").and_then(|v| v.as_bool()))
        else {
            continue;
        };
        let why = body.get("why").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        out.entry(seq).or_insert((field, why));
    }
    out
}

/// The seqs of every refusal in `events` whose recorded verification says it
/// was field evidence - the verified set a model-level reader receives, since
/// `model` cannot run `serve`'s transcript check itself. A refusal only ever
/// sets the "proven" label of a trial; it settles nothing by itself.
pub fn attested_field_refusals(events: &[Event]) -> HashSet<i64> {
    recorded_refusal_verdicts(events).into_iter().filter(|(_, (field, _))| *field).map(|(seq, _)| seq).collect()
}

// ------------------------------------------ session identity for every write
//
// Which Claude Code session - and which tool call in it - made a write. The
// tool server stamps every write it makes with `Att`, spliced into the event
// body as the trailing key `"att"` (after `because` and `teeth_trial`, by the
// same byte splice). It is a CLAIM, made while the call runs: the server can
// only refuse on positive evidence of a side door, never wait for a line to
// reach the disk. Whether the claim holds is decided once, at a Stop of
// the session, against its whole transcript (`serve::attest::verify_write`),
// and recorded here as one `gate_stood_aside` by actor `attester` per write
// (entity = the item, body `{event_seq, attested, session, agent_id, why}`).
// Every reader of attestation reads that record, never a live transcript.

/// `inflight` value: the call's tool_use line was already in the session's
/// transcript while the call ran, under the same tool and arguments.
pub const INFLIGHT_SEEN: &str = "seen";

/// `inflight` value: the tool_use line was not on disk yet (or no transcript
/// of the session was) - never a refusal; the Stop decides.
pub const INFLIGHT_UNSEEN: &str = "unseen";

/// `inflight` value: positive evidence of a side door (`Att::side_door` says
/// which). Recorded, refuses nothing by itself.
pub const INFLIGHT_SIDE_DOOR: &str = "side-door";

/// The stamp a write through the tool server carries (see the section above).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Att {
    /// `claudecode/toolUseId` from the call's `_meta`, when it carried one.
    pub tool_use_id: Option<String>,
    /// `args_digest` of the call's arguments exactly as they arrived.
    pub args_sha256: String,
    /// `CLAUDE_CODE_SESSION_ID` of the server, fixed when it started: a hint.
    pub session_hint: Option<String>,
    /// `INFLIGHT_SEEN`, `INFLIGHT_UNSEEN` or `INFLIGHT_SIDE_DOOR`. The tool
    /// server always sets it (a replica's queued write replayed at the drain
    /// carries no `_meta`, so it reads `INFLIGHT_SIDE_DOOR`); `None` only in a
    /// body some other program wrote.
    pub inflight: Option<String>,
    /// Why the call is a side door, with `INFLIGHT_SIDE_DOOR`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_door: Option<String>,
    /// ONLY on a write that takes a pinned note down (the unpin tool, a revise that
    /// removes `Always`, a retract of a pinned note): what the tool server found
    /// when it let the call through. A field of its own, written by the tool
    /// server alone, never read back out of the writer's `because`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpin: Option<UnpinStamp>,
}

/// How the tool server came to let a pinned note come down (`Att::unpin`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnpinStamp {
    /// `UNPIN_CHECK_FAILED`, `UNPIN_NO_USE` or `UNPIN_OWNER_WORDS`.
    pub kind: String,
    /// True only when THOR's hook saw, in this session's transcript, the owner's own
    /// whole message quoted in the reason (`serve::unpin_gate`). The one thing that
    /// counts as the owner's words.
    pub witnessed: bool,
    /// For `UNPIN_FOLDED`: the id of the LIVE, PINNED note that now carries the point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
}

/// A fold, not a loss: a retract whose reason names the id of a live pinned note.
pub const UNPIN_FOLDED: &str = "folded";

/// The note carried a check and that check no longer held: proven out of date.
pub const UNPIN_CHECK_FAILED: &str = "check_failed";
/// The note carried no check and had no use in the last 90 days and no revision in the last 30.
pub const UNPIN_NO_USE: &str = "no_use";
/// The owner's own words, quoted whole and witnessed by the hook.
pub const UNPIN_OWNER_WORDS: &str = "owner_words";

/// The digest of a tool call's arguments: `hash_event("", <canonical JSON>)`,
/// where the canonical JSON is `serde_json`'s own serialisation of the value
/// (keys sorted: this workspace does not enable `preserve_order`). Measured
/// equal for the arguments the tool server receives and the input the
/// transcript's tool_use line holds.
pub fn args_digest(args: &serde_json::Value) -> String {
    thor_core::event_store::hash_event("", &serde_json::to_string(args).unwrap_or_default())
}

/// `body` with one more trailing key, `"att":{...}`, spliced on exactly the
/// way `body_with_because` splices `because`. `att_of` is its one reader.
pub(super) fn body_with_att(body: &str, att: &Att) -> Result<String, serde_json::Error> {
    let att = serde_json::to_string(att)?;
    debug_assert!(body.ends_with('}'), "every event body written here is a JSON object");
    Ok(format!("{},\"att\":{att}}}", &body[..body.len() - 1]))
}

/// `body`, stamped with `att` when there is one - the one splice every writer
/// of a stamped event uses (`serve::mark` included).
pub fn with_att(body: String, att: Option<&Att>) -> Result<String, serde_json::Error> {
    match att {
        Some(att) => body_with_att(&body, att),
        None => Ok(body),
    }
}

/// The stamp an event body carries, if any.
pub fn att_of(body: &str) -> Option<Att> {
    let value = serde_json::from_str::<serde_json::Value>(body).ok()?;
    serde_json::from_value(value.get("att")?.clone()).ok()
}

/// The event kinds a write tool of the tool server appends: the writes a
/// session's Stop verifies.
pub const ATTESTED_WRITE_KINDS: &[EventKind] = &[
    EventKind::FactCreated,
    EventKind::FactRevised,
    EventKind::FactRetracted,
    EventKind::FactResolved,
    EventKind::ItemMarkedUseful,
    EventKind::ItemMarkedNoise,
];

/// One recorded verification of a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteVerdict {
    pub attested: bool,
    pub session: String,
    pub agent_id: Option<String>,
    pub why: String,
}

/// What the attester found about one write: the item, the log seq of the write, whether it was
/// an attested THOR call, the agent that made it and the reason.
#[derive(Clone, Copy)]
pub struct WriteCheck<'a> {
    pub entity_id: &'a str,
    pub event_seq: i64,
    pub attested: bool,
    pub agent_id: Option<&'a str>,
    pub why: &'a str,
}

/// Record the verification of the write at log seq `event_seq` (on item
/// `entity_id`), once. Only THOR's attester writes this (`actor` must be
/// `ATTESTER_ACTOR`); a second verification of the same write appends nothing
/// and returns `Ok(None)` - the first recorded verdict is the one every
/// reader uses.
pub fn record_write_verification(store: &mut EventStore, session_id: &str, actor: SystemActor, check: &WriteCheck) -> Result<Option<Event>, WriteError> {
    record_write_verification_by(store, session_id, session_id, actor, check)
}

/// `record_write_verification`, recorded at the Stop of ANOTHER session
/// The verdict names the write's own session in its
/// body, while the event itself is stamped with the recording session - so a
/// session that checks another's writes never makes that one look active.
pub fn record_write_verification_by(store: &mut EventStore, recorder: &str, session_id: &str, actor: SystemActor, check: &WriteCheck) -> Result<Option<Event>, WriteError> {
    let WriteCheck { entity_id, event_seq, attested, agent_id, why } = *check;
    if actor.name() != ATTESTER_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("a write's verification is recorded by THOR's attester only, not by '{}'", actor.name()),
            fix: "let the Stop hook record it (serve::attest::record_write_verifications)".to_string(),
        }));
    }
    let events = store.get_events_by_entity(entity_id).map_err(|e| WriteError::Store(e.into()))?;
    if recorded_write_verdicts(&events).contains_key(&event_seq) {
        return Ok(None);
    }
    let name = fence(store, actor.into(), entity_id)?;
    let body = serde_json::json!({
        "event_seq": event_seq,
        "attested": attested,
        "session": session_id,
        "agent_id": agent_id,
        "why": why,
    })
    .to_string();
    store
        .append_event(recorder, recorder, name, EventKind::GateStoodAside, entity_id, None, &body)
        .map(Some)
        .map_err(WriteError::Store)
}

/// Every recorded write verification in `events`: write seq -> verdict. The
/// first one recorded for a write counts; only events by `ATTESTER_ACTOR`
/// are read.
pub fn recorded_write_verdicts(events: &[Event]) -> HashMap<i64, WriteVerdict> {
    let mut out: HashMap<i64, WriteVerdict> = HashMap::new();
    for e in events.iter().filter(|e| e.kind == EventKind::GateStoodAside && e.actor == ATTESTER_ACTOR) {
        let Ok(body) = serde_json::from_str::<serde_json::Value>(&e.body) else { continue };
        let (Some(seq), Some(attested)) =
            (body.get("event_seq").and_then(|v| v.as_i64()), body.get("attested").and_then(|v| v.as_bool()))
        else {
            continue;
        };
        let text = |key: &str| body.get(key).and_then(|v| v.as_str()).map(str::to_string);
        out.entry(seq).or_insert(WriteVerdict {
            attested,
            session: text("session").unwrap_or_default(),
            agent_id: text("agent_id"),
            why: text("why").unwrap_or_default(),
        });
    }
    out
}

/// The seqs of every write whose recorded verification says it was made
/// through an attested THOR call - the one set every judgement-debt reader
/// resets on. An unreadable log is an error: an empty set would read as "no
/// verdict was attested" and ask more, but silently.
pub fn attested_write_seqs(store: &EventStore) -> anyhow::Result<HashSet<i64>> {
    let events = store.events_of_kinds(&[EventKind::GateStoodAside], 0)?;
    Ok(recorded_write_verdicts(&events).into_iter().filter(|(_, v)| v.attested).map(|(seq, _)| seq).collect())
}

/// An in-memory store holding exactly `item`, written as a raw `fact_created`
/// with no gate at all: THOR's trial runs the hook's own pipeline against a
/// store like this one, so it tries the item exactly as it would be written,
/// never as the gate would have shaped it. It is a store of its own, in
/// memory: nothing here can reach any store on disk.
pub fn one_item_store(item: &Item) -> anyhow::Result<EventStore> {
    one_item_store_among(item, &[])
}

/// `one_item_store`, in a world that also KNOWS the projects named in
/// `others`. The hook sends a command run in the folder of another
/// KNOWN project (`cd ../other && git push`) to that project's rules, so a
/// rule of this project does not apply there; a store that holds one rule
/// knows no other project, and a trial in it refused calls the live hook lets
/// through
/// as refused by a rule of this project). Each other project is made known by
/// one inert Report - it can never fire, it only makes the project known.
pub fn one_item_store_among(item: &Item, others: &[String]) -> anyhow::Result<EventStore> {
    let mut store = EventStore::in_memory()?;
    let body = canonical_body(item)?;
    store.append_event("trial", "trial", "trial", EventKind::FactCreated, &item.id, None, &body)?;
    for (n, project) in others.iter().enumerate() {
        let known = Item {
            id: format!("trial-known-project-{n}"),
            kind: Kind::Report,
            text: "a project this memory knows".to_string(),
            bindings: vec![],
            severity: None,
            project: Some(project.clone()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        store.append_event("trial", "trial", "trial", EventKind::FactCreated, &known.id, None, &canonical_body(&known)?)?;
    }
    Ok(store)
}

/// The actor of the retired `serve probe-teeth` subcommand (`serve retest` replaced it
/// with `serve retest`). Kept as a RESERVED name only, so nothing can ever
/// write as it again; a probe event on the log settles nothing and is never
/// field evidence - doctor counts it apart.
pub const TEETH_PROBE_ACTOR: &str = "teeth-probe";
