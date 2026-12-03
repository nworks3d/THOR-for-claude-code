use super::*;

/// What a copy (replica) says when a take-down of a pinned note is queued: the
/// owner's own words can only be witnessed in a session on the main machine.
pub(crate) const REPLICA_TAKEDOWN_NOTE: &str = "A pinned note comes down on the main machine only: the owner's own words cannot be \
     witnessed from a copy, so this is judged there, by the same rule (proven out of date and unused).";

/// What a copy (replica) says when a pin is queued: the owner's own words cannot be witnessed from a
/// copy either, so the main machine judges it by the same rule.
pub(crate) const REPLICA_PIN_NOTE: &str = "A pin is added on the main machine only, and only with the owner's whole message quoted in `because`: his own words cannot be witnessed from a copy, so it is judged there.";

/// What a copy (replica) says when a change that loosens a rule needing the
/// owner's go is queued: his own words cannot be witnessed from a copy either.
pub(crate) const REPLICA_LOOSEN_NOTE: &str = "A rule that needs the owner's go is changed on the main machine only: the owner's own words cannot be witnessed from a copy, so this is judged there, by the same rule (his whole message quoted in the reason).";

/// The on-the-spot refusal of a REVISE that would turn an item into an
/// evaluation report at a replica. A copy's weekly-check report is filed
/// NEW with remember: the copy's Stop attests that one from the session's
/// transcript (`serve::copy_eval`), and nothing attests a revise.
pub(crate) const REPLICA_EVALUATION_REFUSAL: &str = "REFUSED: a weekly-check report is filed with remember (kind report, tag \
evaluation-report), in the session that ran the check - a revise cannot turn an existing item into one from a replica. \
Nothing was queued.";

/// What every writing tool answers when the memory it serves is a read-only
/// copy (a laptop's): nothing is written there.
pub(crate) const READ_ONLY_COPY_LINE: &str = "This memory is a read-only copy of another computer's memory, so nothing was saved here. Notes are saved on the main computer: say it again in a session there, and it shows up here after the next refresh.";

/// What a replica adds to the 'queued' reply of a weekly-check report.
pub(crate) const REPLICA_EVALUATION_HINT: &str = " This is a weekly-check report: it counts once the main machine has its proof. When \
this turn ends, THOR checks the filing against the session's own transcript and hands you one more call to make (a note \
tagged copy-attestation, with the text copied exactly); the report is then applied on the next drain.";

/// The note a queued take-down or loosening carries: a pinned note coming down, or a rule that
/// needs the owner's go changing, is judged on the main machine only.
pub(crate) fn replica_note(takedown: bool, loosen: bool) -> Option<&'static str> {
    if takedown {
        Some(REPLICA_TAKEDOWN_NOTE)
    } else if loosen {
        Some(REPLICA_LOOSEN_NOTE)
    } else {
        None
    }
}

/// `queued` with a replica's note appended, when there is one.
pub(crate) fn with_note(queued: String, note: Option<&str>) -> String {
    match note {
        Some(note) => format!("{queued} {note}"),
        None => queued,
    }
}

/// A REPLICA JUDGES WHAT IT CAN, ON THE SPOT. A replica queues a write
/// for the main machine, and a refusal there reaches only the drain's report
/// (and doctor), never the session that wrote it. So every ground that needs
/// no working copy runs here first and refuses right away: an evaluation
/// report filing (it can only be attested on the main machine), a reserved
/// id, a `teeth:` label, and the whole pure write gate - A4 (a check whose
/// literal the text does not name) and the note track included. The trial
/// itself needs the working copy, so it still runs at the drain.
pub(crate) fn replica_refusal_for_remember(store: &EventStore, args: &RememberArgs) -> Result<(), String> {
    refuse_a_forged_teeth_tag(&args.id, &args.tags)?;
    refuse_an_open_point_tag(&args.tags, None)?;
    refuse_a_dispute_without_reason(args.because.as_deref(), &args.legitimate_calls, &args.may_change, &args.accept_refusing)?;
    let item = remembered_item(args)?;
    model::store::fence(store, ACTOR.into(), &item.id).map_err(|e| format!("REFUSED: {e}"))?;
    // A copy's proof of its weekly check travels as a note (`serve::copy_eval`):
    // one that was changed on the way could never be counted, so it is refused
    // here, while the session can still repeat the call.
    if item.kind == Kind::Report && item.tags.iter().any(|t| t == serve::copy_eval::ATTESTATION_TAG) {
        serve::copy_eval::check_attestation_note(&item.id, item.project.as_deref(), &item.text)?;
    }
    let root = model::store::project_root_for(store, item.project.as_deref());
    model::gate::with_project_root(root, || model::gate::declare(&normalized_item(&item))).map_err(|r| gate_refusal(r, store))
}

/// `replica_refusal_for_remember`, for a revise: judged against the
/// replica's own copy of the item, when it has one (a write it has not seen
/// yet is left to the drain), including the widened weakenings and A4.
pub(crate) fn replica_refusal_for_revise(store: &EventStore, args: &ReviseArgs) -> Result<(), String> {
    refuse_a_forged_teeth_tag(&args.id, args.tags.as_deref().unwrap_or(&[]))?;
    refuse_a_dispute_without_reason(args.because.as_deref(), &args.legitimate_calls, &args.may_change, &args.accept_refusing)?;
    refuse_a_short_confirmation(store, args)?;
    model::store::fence(store, ACTOR.into(), &args.id).map_err(|e| format!("REFUSED: {e}"))?;
    let Ok(existing) = model::store::show(store, &args.id) else { return Ok(()) };
    refuse_an_open_point_tag(args.tags.as_deref().unwrap_or(&[]), Some(&existing))?;
    let plan = plan_revise(&existing, args)?;
    if is_evaluation_report(&plan.updated) && (!is_evaluation_report(&existing) || existing.project != plan.updated.project) {
        return Err(REPLICA_EVALUATION_REFUSAL.to_string());
    }
    // Judged without THOR's own label, exactly as `revise` judges it.
    let unlabelled = |item: &Item| {
        let mut out = normalized_item(item);
        out.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
        out
    };
    let (before, updated) = (normalized_item(&existing), unlabelled(&plan.updated));
    // The same project-root test `remember` makes, so a file at the top of the
    // project's folder is as good an anchor here as there.
    let root = model::store::project_root_for(store, updated.project.as_deref());
    model::gate::with_project_root(root, || {
        model::gate::revise_refusals(&unlabelled(&plan.gate_existing), &before, &updated, args.because.as_deref(), true)
    })
    .map_err(|r| gate_refusal(r, store))
}

/// What replaying one captured call did at the authority.
///
/// Deliberately two cases and not a bool: the drain has to be able to PRINT
/// what happened, and "refused because the falsifier is missing" is the only
/// thing that will ever tell the owner why a thought he wrote on his phone is
/// not in his memory.
#[derive(Debug, Clone)]
pub enum CapturedOutcome {
    /// The write landed. Carries the tool's own success line.
    Applied(String),
    /// The write did not land, with the reason: the gate refused it, the
    /// arguments would not parse, or this build does not know that tool.
    NotApplied(String),
}

/// The tools a capture inbox can hold, and how a drain replays each one against the authority's
/// store: ONE table, so a tool cannot be replayable but unlisted or listed but unreplayable.
/// Every one of them appends to the log (a mark writes an event, pin and unpin go through revise,
/// resolve settles a divergence), so a replica must queue them all, or its chain stops being a
/// prefix of the authority's and the next shipment is refused as a fork.
macro_rules! replayable_tools {
    ($($tool:literal => $args:ty, |$server:ident, $raw:ident, $call:ident| $replay:expr;)*) => {
        /// Every tool this build can replay from a capture inbox.
        ///
        /// A replica queues CALLS, and the authority replays them; a newer replica can queue a call
        /// this build has never heard of. With this list the drain checks the WHOLE batch before
        /// applying any of it (`unreplayable_tools`), instead of finding out one op at a time in
        /// the middle of a batch it then acks.
        pub const REPLAYABLE_TOOLS: &[&str] = &[$($tool),*];

        impl ThorMcpServer {
            /// The text the tool answers for the captured call, or `None` for a tool this build
            /// does not replay.
            async fn replay(&self, op: &InboxOp) -> Option<String> {
                match op.tool.as_str() {
                    $($tool => {
                        let $server = self;
                        let $raw = RawArgs(op.args.clone());
                        Some(match serde_json::from_value::<$args>(op.args.clone()) {
                            Ok($call) => $replay.await,
                            Err(e) => format!("arguments do not parse as a {} call: {e}", $tool),
                        })
                    })*
                    _ => None,
                }
            }
        }
    };
}

replayable_tools! {
    "remember" => RememberArgs, |srv, raw, args| srv.remember(Meta::new(), raw, Parameters(args));
    "revise" => ReviseArgs, |srv, raw, args| srv.revise(Meta::new(), raw, Parameters(args));
    "retract" => RetractArgs, |srv, raw, args| srv.retract(Meta::new(), raw, Parameters(args));
    "pin" => PinArgs, |srv, raw, args| srv.pin(Meta::new(), raw, Parameters(args));
    "unpin" => UnpinArgs, |srv, raw, args| srv.unpin(Meta::new(), raw, Parameters(args));
    "resolve" => ResolveArgs, |srv, raw, args| srv.resolve(Meta::new(), raw, Parameters(args));
    "mark" => MarkArgs, |srv, raw, args| srv.mark(Meta::new(), raw, Parameters(args));
    "shelve" => ShelveArgs, |srv, raw, args| srv.shelve(raw, Parameters(args));
}

/// The captures in `ops` naming a tool THIS build cannot replay, deduplicated
/// and in a stable order. Empty means the batch can be applied in full.
pub fn unreplayable_tools(ops: &[InboxOp]) -> Vec<String> {
    let mut unknown: Vec<String> = ops
        .iter()
        .map(|op| op.tool.clone())
        .filter(|tool| !REPLAYABLE_TOOLS.contains(&tool.as_str()) && tool.as_str() != serve::copy_eval::LEGACY_ATTEST_TOOL)
        .collect();
    unknown.sort();
    unknown.dedup();
    unknown
}

impl ThorMcpServer {
    /// Replay one captured call against THIS store, as if the caller had made
    /// it here. The write gate runs now, at the authority, which is the whole
    /// reason the capture kept the CALL instead of a finished item.
    ///
    /// The classification matches the SUCCESS shape and not a failure shape:
    /// the tools answer in prose, and their refusals share no single prefix
    /// ("REFUSED: " from the gate on remember/revise, "refused: " from
    /// retract, "invalid 'kind': " from argument parsing). Matching the success
    /// lines instead means an answer nobody anticipated counts as NOT applied.
    /// That is the safe direction: a capture wrongly reported failed gets
    /// looked at, while one wrongly reported applied is simply gone.
    pub async fn apply_captured(&self, op: &InboxOp) -> CapturedOutcome {
        if self.inbox.is_some() {
            return CapturedOutcome::NotApplied(
                "this server is itself in replica divert mode, so replaying here would only \
                 re-queue the call. Drain into the authority's store, never into a replica."
                    .to_string(),
            );
        }
        // The queue clears whether or not a call landed, so the reply must not promise that
        // the capture is kept; it says where the copy is instead.
        let text = self.replay(op).await.unwrap_or_else(|| {
            format!(
                "unknown captured tool '{}' - the replica that captured this runs a NEWER \
                 build than this authority, so this call cannot be replayed here and the queue \
                 clears anyway. The drain that replays a queue keeps every call that did not \
                 land in .stranded-captures.jsonl beside the store: update the authority to the \
                 replica's build, then replay it from that file.",
                op.tool
            )
        });
        // The first words of every success line of every captured tool, listed once. A tool
        // whose line is missing here is reported NOT applied even when it landed. "already
        // pinned" and "already unpinned" are successes: the item is in the state the call asked
        // for.
        const LANDED: &[&str] = &[
            "stored ",
            "revised ",
            "retracted ",
            "pinned ",
            "unpinned ",
            "already pinned",
            "already unpinned",
            "resolved ",
            "marked useful: ",
            "marked noise: ",
            "filed ",
            "retired ",
        ];
        if LANDED.iter().any(|prefix| text.starts_with(prefix)) {
            CapturedOutcome::Applied(text)
        } else {
            CapturedOutcome::NotApplied(text)
        }
    }
}
