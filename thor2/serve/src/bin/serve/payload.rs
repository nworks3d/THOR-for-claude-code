use super::*;

/// Whether this payload arrives from inside a Task-tool subagent rather than
/// the owner's own main session. `agent_id` is Claude Code's own documented
/// signal for exactly this question - the hooks reference describes it as
/// "present only when the hook fires inside a subagent call... use this to
/// distinguish subagent hook calls from main-thread calls." No other field is
/// used, and none is inferred: a check that misfires on the owner's OWN main
/// session would silently blind it, which is worse than the gap this closes
/// (see INJECTION-FRAMING.md for what else was checked and ruled
/// out).
///
/// Confirmed against Claude Code's own hooks documentation:
/// `SessionStart` fires ONLY in the main session (it never fires for a
/// subagent at all, so a subagent gate on that arm would be dead code - see
/// `INJECTION-FRAMING.md`'s own addendum); `PreToolUse`, `UserPromptSubmit`
/// and `Stop` DO fire inside a subagent, and `agent_id`/`agent_type` are only
/// ever present in that case - which is exactly why this predicate gates
/// Lane C's capture guard (C1/C2/C3, `capture_flag`/`capture_stop_check`/
/// `capture_sink_check` below): a subagent's own task prompt is written by an
/// orchestrating agent, not the owner, and is often full of the very words
/// ("always", "never", "from now on") this guard watches for - flagging it
/// would deadlock the subagent's own Stop on a "decision" the owner never
/// made.
///
/// Also read, independently, at every other subagent-scoped gate in
/// `hook_once`'s `Stop` arm: `setup_debt` (no owner in the room for a setup
/// conversation either); the Response Guard's two verdict computations
/// (`is_subagent`, local to that arm, passed INTO `respond::guard_verdict`
/// rather than gating the call - see that arm's own `is_subagent` doc
/// comment); and the three memory-upkeep debts `crowding_debt`,
/// `judgement_debt` and `stale_guard_stop_check` (the false-proof debt).
/// Settling any of those three - `mark` for `judgement_debt`,
/// `revise`/`retract` for `crowding_debt` and the false-proof debt - is a
/// write through the tool server, and every such write is stamped with a
/// session identity a subagent shares with its own main session (see
/// `crowding_debt`'s and `judgement_debt`'s own doc comments), so a subagent
/// settling any of the three would write a record that later reads as though
/// the owner dealt with it himself, though he never read the item at all - a
/// false record, worse than the gap silence leaves - and it would spend a
/// whole agent run on upkeep the owner himself will never see asked or
/// answered. agents working among themselves are not
/// held by any of this; it applies only to what is addressed to the owner.
/// Each of these gates decides its own scope independently, at its own call
/// site, rather than sharing one early return - see the comments there for
/// the per-gate shape that keeps a later change to any one of them from
/// silencing another.
pub(crate) fn payload_is_from_a_subagent(payload: &Value) -> bool {
    payload.get("agent_id").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty())
}

/// Whether a Stop payload says the OWNER reads this answer himself:
/// `"owner_reads_answer": true`, a field THOR defines (Claude Code never sends
/// it). Only a literal JSON `true` counts; absent, `false` or anything else
/// reads as "no".
///
/// WHY IT EXISTS. An agent's answer is normally read by the
/// session that spawned it, so a Stop that carries `agent_id` skips every
/// rulebook rule marked `owner_reading_only` (short, a plain summary first, no
/// reflexive disclaimers). A program that drives a local model for the owner
/// sends `agent_id` for a different reason: so its calls never count toward an
/// assistant session's upkeep or judgement debt. But the owner reads that
/// model's answers directly, in his own chat, and those are exactly the
/// answers the reading rules are for. With this field set, the Response Guard
/// judges the answer as one the owner reads, while every debt in the Stop arm
/// still sees an agent (`payload_is_from_a_subagent`) and leaves it alone.
/// Without `agent_id` the field changes nothing: the owner's own session
/// already gets every rule.
pub(crate) fn payload_says_the_owner_reads_the_answer(payload: &Value) -> bool {
    payload.get("owner_reads_answer").and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Keep the reply the Response Guard just judged in the real-call corpus
/// (`serve::corpus`), with what the guard said, so the standing sweep can try
/// the answer rulebook against it later. Nothing is read again: the reply, the
/// prompt and the turn's commands are what the verdict was made from.
// Each argument is a different input of one operation, passed as they are by its 2 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_reply_in_corpus(
    db_path: &Path,
    payload: &Value,
    session_id: &str,
    msg: &str,
    last_prompt: &str,
    commands: &[String],
    verdict: &respond::GuardVerdict,
    no_record: bool,
) {
    if no_record {
        return;
    }
    let cwd = payload.get("cwd").and_then(|v| v.as_str()).unwrap_or_default();
    let said = verdict.block_reason.as_deref().or(verdict.warn_reason.as_deref()).or(verdict.next_prompt_reason.as_deref()).unwrap_or_default();
    let row = serve::corpus::reply_row(&serve::corpus::ReplyJudged { t: time::now_unix(), session: session_id, subagent: payload_is_from_a_subagent(payload), owner_reads: payload_says_the_owner_reads_the_answer(payload), cwd, reply: msg, prompt: last_prompt, commands, held: verdict.block_reason.is_some(), warn: verdict.warn_reason.is_some() || verdict.next_prompt_reason.is_some(), why: said });
    serve::corpus::record_reply(db_path, &row);
}

/// A breach of a rule that is said at the next prompt (`on_break: next_prompt`) holds nothing now:
/// the line waits for the session's next prompt (`serve::reply_breach`). Never for a subagent, whose
/// session shares its main session's id, and never on a run that records nothing.
pub(crate) fn say_breach_at_next_prompt(
    db_path: &Path,
    session_id: &str,
    verdict: &respond::GuardVerdict,
    is_subagent: bool,
    no_record: bool,
) {
    if let (Some(line), false, false) = (&verdict.next_prompt_reason, is_subagent, no_record) {
        serve::reply_breach::record(db_path, session_id, line);
    }
}

/// The transcript the payload names, read at most ONCE per Stop however many
/// of the Stop's steps look at it: a long session's file is large, and reading
/// and parsing it once per step cost seconds. `None` text on anything
/// unreadable (no `transcript_path`, the file is gone), fail-open.
pub(crate) struct StopTranscript {
    path: Option<std::path::PathBuf>,
    text: std::cell::OnceCell<Option<String>>,
    reads: std::cell::Cell<u32>,
}

impl StopTranscript {
    pub(crate) fn of(payload: &Value) -> Self {
        let path = payload.get("transcript_path").and_then(|v| v.as_str()).map(std::path::PathBuf::from);
        Self { path, text: std::cell::OnceCell::new(), reads: std::cell::Cell::new(0) }
    }

    /// The file's text: read the first time, kept for every later call.
    pub(crate) fn text(&self) -> Option<&str> {
        self.text
            .get_or_init(|| {
                let path = self.path.as_ref()?;
                self.reads.set(self.reads.get() + 1);
                std::fs::read_to_string(path).ok()
            })
            .as_deref()
    }

    /// How many times the file was actually read from disk.
    #[cfg(test)]
    pub(crate) fn reads(&self) -> u32 {
        self.reads.get()
    }

    /// The owner's own last typed prompt (`respond::last_user_prompt`, for the
    /// guard's `list_request_any_of` exemption) and the shell commands the
    /// assistant ran in this turn (`respond::turn_commands`). Both are empty on
    /// an unreadable transcript: the exemption then does not apply and no
    /// evidence is claimed.
    pub(crate) fn turn_view(&self) -> (String, Vec<String>) {
        match self.text() {
            Some(text) => (respond::last_user_prompt(text).unwrap_or_default(), respond::turn_commands(text)),
            None => (String::new(), Vec::new()),
        }
    }
}

/// This invocation's own session identity: the payload's own `session_id`
/// when it is a real, non-empty string, or - only when that is missing -
/// a value made up fresh for this one process, never shared with any other
/// call.
///
/// Why: measured against a copy of the live store on
/// The old fallback was the bare literal `"hook"`, shared by
/// EVERY call that ever reached it: a scratch probe over a copy of the real
/// store (never the live one) found 27 distinct items already served under
/// the literal session_id `"hook"` - proof this fallback has already fired
/// for real, more than once, and every one of those firings landed in the
/// SAME bucket. `judgement_debt`'s own session filter
/// (`EventStore::served_ids_in_session`) is only as honest as the identity
/// behind it: if this session's own call and some earlier, unrelated call
/// both fall back to the one shared constant, this session inherits
/// whatever the other one served, which is exactly the "asked to judge
/// something it never saw fire" defect this whole file's `judgement_debt`
/// and `crowding_debt` exist to prevent - just moved one layer down, into
/// the identity the filters trust rather than into the filters themselves.
///
/// A FRESH, ONE-OFF VALUE IS THE HONEST DEGRADATION. This binary is one-shot
/// per hook event (see this file's own module doc comment: JSON in, JSON
/// out, exit), so a missing `session_id` already means nothing here can
/// truthfully be tied to any other call, before or after. Manufacturing a
/// unique identity instead of a shared one cannot make that worse - a call
/// with no real session_id still records its own delivery under SOME
/// identity, and every debt that reads it back (`served_ids_in_session`,
/// the crowding watermark, the teeth-asked sidecar) simply finds nothing
/// under a brand new value and stays quiet, the same safe "owes nothing"
/// answer a session that truly saw nothing already gets. What it no longer
/// does is let two unrelated callers merge into one.
///
/// No new dependency for this: `std::process::id()` plus a nanosecond
/// timestamp is unique enough for a defensive fallback that a correctly
/// behaving Claude Code installation should never actually reach.
pub(crate) fn resolve_session_id(payload: &Value) -> String {
    match payload.get("session_id").and_then(|v| v.as_str()) {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => fresh_session_id(),
    }
}

pub(crate) fn fresh_session_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("no-session-id-{}-{nanos}", std::process::id())
}

/// How this session was started, and whether that makes it headless
/// (`session_start::entrypoint_is_headless`). Claude Code names it in
/// `CLAUDE_CODE_ENTRYPOINT`; failing that, in the head of the session's
/// transcript (`"entrypoint":"..."` on every line). Neither found: not
/// headless, so a session of an unknown kind is served exactly as before.
pub(crate) struct SessionKind {
    pub(crate) entrypoint: String,
    pub(crate) from: &'static str,
    pub(crate) headless: bool,
}

/// Whether a person reads this session (`session_start::is_attended`), from the environment Claude
/// Code gave this process.
pub(crate) fn kind_is_attended(kind: &SessionKind) -> bool {
    !diagnose_run() && session_start::is_attended(&kind.entrypoint, std::env::var(session_start::ATTENDED_ENV).ok().as_deref())
}

/// Set when this process is a `hook --diagnose` run: a probe by design (a caller that is not an
/// assistant harness asks whether the hook could look). Such a run writes nothing that counts as
/// evidence of what the owner typed or did: no owner prompt record, no evaluation start, no move of
/// the setting-file record. (`--no-record` writes nothing at all.)
pub(crate) static DIAGNOSE_RUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn diagnose_run() -> bool {
    DIAGNOSE_RUN.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn session_kind(payload: &Value) -> SessionKind {
    if let Ok(entrypoint) = std::env::var("CLAUDE_CODE_ENTRYPOINT") {
        if !entrypoint.trim().is_empty() {
            let headless = session_start::entrypoint_is_headless(&entrypoint);
            return SessionKind { entrypoint, from: "env", headless };
        }
    }
    let head = payload.get("transcript_path").and_then(|v| v.as_str()).and_then(|path| {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        std::fs::File::open(path).ok()?.take(65_536).read_to_end(&mut bytes).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    });
    match head.as_deref().and_then(session_start::entrypoint_in_transcript_head) {
        Some(entrypoint) => {
            let headless = session_start::entrypoint_is_headless(&entrypoint);
            SessionKind { entrypoint, from: "transcript", headless }
        }
        None => SessionKind { entrypoint: String::new(), from: "none", headless: false },
    }
}
