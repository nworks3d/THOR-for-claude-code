#[derive(Debug, Clone)]
pub struct Event {
    pub seq: i64,
    pub event_uuid: String,
    pub session_id: String,
    pub lineage_id: String,
    pub actor: String,
    pub kind: EventKind,
    pub entity_id: String,
    pub parent_rev: Option<String>,
    pub body: String,
    pub body_ch: String,
    pub prev_hash: String,
    pub this_hash: String,
}

/// One event as shipped between machines (log shipping). Exactly the JSONL
/// backup field set: the fact-content quad + provenance + the authority's seq and
/// this_hash. `event_uuid` and `prev_hash` are deliberately omitted - event_uuid
/// is local identity (regenerated on ingest, never hashed) and prev_hash is
/// implied by the receiver's own chain tail (that IS the continuity check).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ShippedEvent {
    pub seq: i64,
    pub session_id: String,
    pub lineage_id: String,
    pub actor: String,
    pub kind: String,
    pub entity_id: String,
    #[serde(default)]
    pub parent_rev: Option<String>,
    pub body: String,
    pub this_hash: String,
}

impl Event {
    /// Wire form for shipping this event to a replica.
    pub fn to_shipped(&self) -> ShippedEvent {
        ShippedEvent {
            seq: self.seq,
            session_id: self.session_id.clone(),
            lineage_id: self.lineage_id.clone(),
            actor: self.actor.clone(),
            kind: self.kind.as_str().to_string(),
            entity_id: self.entity_id.clone(),
            parent_rev: self.parent_rev.clone(),
            body: self.body.clone(),
            this_hash: self.this_hash.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    FactCreated,
    FactRevised,
    FactSuperseded,
    FactRetracted,
    FactReasserted,
    FactEchoed,
    FactResolved,
    /// Reassigns the fact's PROJECT scope (body = `{"project":"<key>"}` or
    /// `{"project":null}` for global). Never changes the head-set; folded like a
    /// no-op for heads, read only by the project fold (see cas::compute_projects).
    FactReprojected,
    /// A model-layer item was served at a gate. Head-neutral, like
    /// FactReasserted/FactEchoed/FactReprojected: it records delivery
    /// telemetry only, never the fact content. Defined here so a later phase
    /// can append it without changing this enum again; not yet written by
    /// any code path in this workspace (see crate `model`'s `served` module).
    ItemServed,
    /// A model-layer item was marked useful - the other half of the decay
    /// doctrine (see crate `serve`'s `decay` module): an item served
    /// repeatedly and never marked useful eventually stops reaching an
    /// injection surface, and a single mark here cancels that permanently.
    /// Head-neutral, exactly like `ItemServed`: telemetry only, never fact
    /// content (see crate `model`'s `marked` module for the body shape).
    ItemMarkedUseful,
    /// A model-layer item was marked NOISE where it fired - the reader saying
    /// "this did not belong here". Head-neutral, exactly like `ItemServed`
    /// and `ItemMarkedUseful`: telemetry only, never fact content.
    ///
    /// Why this exists. Decay by silence was falsified on its
    /// first day of real use: zero usefulness marks occur, so "never marked
    /// useful" is a constant and the rule degenerated into a timer that
    /// retired the most-used rules first. What it needed was the OTHER
    /// signal, and 1.0 already had it - a ledger of 182 explicit noise
    /// judgements the migration left behind. An explicit negative is a real
    /// observation; the absence of a positive is not.
    ItemMarkedNoise,
    /// The write guard REFUSED a call. Head-neutral telemetry, exactly like
    /// the three above: it records that enforcement happened, never fact
    /// content. Body carries the rule id, the target, and the reason.
    ///
    /// WHY THIS EXISTS. Nothing in this log ever recorded that
    /// the gate did anything. Four independent reviews of this system on one
    /// day all reached the same place: the gate is the whole reason 2.0 was
    /// built, and it was the one capability with no measurement at all. This
    /// project had already been caught twice by exactly that shape - proof
    /// coverage nobody counted, crowding the contract forbade reporting - and
    /// both times the lesson was written down and both times it was applied
    /// to something other than the gate itself.
    GateRefused,
    /// The write guard STOOD ASIDE: it had something to say and did not say
    /// it, because this session had already been refused for this attempt.
    ///
    /// Recorded for the same reason a refusal is, and it is the more
    /// important half. A gate that refuses is visible to the person it
    /// refused. A gate that quietly declines to look is visible to nobody,
    /// which is how the once-per-session marker survived unexamined from the
    /// first day of 2.0 until it was read out loud.
    GateStoodAside,
}

impl EventKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EventKind::FactCreated => "fact_created",
            EventKind::FactRevised => "fact_revised",
            EventKind::FactSuperseded => "fact_superseded",
            EventKind::FactRetracted => "fact_retracted",
            EventKind::FactReasserted => "fact_reasserted",
            EventKind::FactEchoed => "fact_echoed",
            EventKind::FactResolved => "fact_resolved",
            EventKind::FactReprojected => "fact_reprojected",
            EventKind::ItemServed => "item_served",
            EventKind::ItemMarkedUseful => "item_marked_useful",
            EventKind::ItemMarkedNoise => "item_marked_noise",
            EventKind::GateRefused => "gate_refused",
            EventKind::GateStoodAside => "gate_stood_aside",
        }
    }

    /// The kind a stored name stands for, the inverse of `as_str`. `None` for a name no build
    /// of THOR writes.
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "fact_created" => Some(EventKind::FactCreated),
            "fact_revised" => Some(EventKind::FactRevised),
            "fact_superseded" => Some(EventKind::FactSuperseded),
            "fact_retracted" => Some(EventKind::FactRetracted),
            "fact_reasserted" => Some(EventKind::FactReasserted),
            "fact_echoed" => Some(EventKind::FactEchoed),
            "fact_resolved" => Some(EventKind::FactResolved),
            "fact_reprojected" => Some(EventKind::FactReprojected),
            "item_served" => Some(EventKind::ItemServed),
            "item_marked_useful" => Some(EventKind::ItemMarkedUseful),
            "item_marked_noise" => Some(EventKind::ItemMarkedNoise),
            "gate_refused" => Some(EventKind::GateRefused),
            "gate_stood_aside" => Some(EventKind::GateStoodAside),
            _ => None,
        }
    }
}

/// A resolve was rejected because the head-set it cited does not match the
/// current head-set (multi-head CAS failure). Carries the fresh head-set so
/// the caller can retry citing exactly what is current.
#[derive(Debug, thiserror::Error)]
#[error("resolve rejected for entity {entity_id}: {reason}; current head-set: {current_heads:?}")]
pub struct ResolveConflict {
    pub entity_id: String,
    pub reason: String,
    pub current_heads: Vec<String>,
}

/// A checked revise/retract was rejected: the entity is unknown, diverged with
/// no parent cited, or the cited parent_rev is not a current head. Carries the
/// fresh head-set so the caller can retry citing exactly what is current -
/// the MCP write path returns this instead of ever minting a silent branch.
#[derive(Debug, thiserror::Error)]
#[error("mutate rejected for entity {entity_id}: {reason}; current head-set: {current_heads:?}")]
pub struct MutateConflict {
    pub entity_id: String,
    pub reason: String,
    pub current_heads: Vec<String>,
}

/// Result of ingesting a shipped batch into a replica (log shipping receiver).
#[derive(Debug)]
pub enum IngestOutcome {
    /// The batch continued our chain. `applied` new events were appended,
    /// `skipped` were already present (idempotent re-ship). `contiguous_seq` /
    /// `tip_hash` are the replica's tip AFTER ingest.
    Applied {
        applied: usize,
        skipped: usize,
        contiguous_seq: i64,
        tip_hash: String,
    },
    /// The batch does NOT continue our chain (a gap, a fork on shared history, or
    /// a tampered payload). NOTHING was written - the whole batch is atomic.
    /// `contiguous_seq` / `tip_hash` are our UNCHANGED tip, so the shipper can
    /// resume from exactly there.
    Rejected {
        reason: String,
        at_seq: i64,
        contiguous_seq: i64,
        tip_hash: String,
    },
}
