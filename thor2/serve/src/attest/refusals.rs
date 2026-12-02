//! Was a refusal a real one: the verdict of a refusal against the transcript, self proof, and which
//! refusals count as field evidence.

use super::*;

/// A refusal's verdict: whether it is field evidence, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verification {
    pub field: bool,
    pub why: String,
}

pub(crate) fn no(why: String) -> Option<Verification> {
    Some(Verification { field: false, why })
}

/// Verify one refusal against its session's transcript under `root` (see this
/// module's doc comment). `None` when it cannot be decided yet: no transcript
/// root, or no transcript file of its session exists on this machine. Every
/// other answer is final and is what gets recorded.
pub fn verify_refusal(store: &EventStore, event: &Event, root: Option<&Path>) -> Option<Verification> {
    if event.kind != EventKind::GateRefused {
        return no(format!("log seq {} is not a refusal", event.seq));
    }
    if event.actor != ASSISTANT_DELIVERY_ACTOR {
        return no(format!("it was recorded under actor '{}', never by the hook of a Claude Code session", event.actor));
    }
    let session = event.session_id.as_str();
    if !is_uuid_shaped(session) {
        return no(format!("session '{session}' is not a Claude Code session id"));
    }
    if store.served_ids_in_session(session).map_or(true, |ids| ids.is_empty()) {
        return no(format!("session {session} shows no other activity in the log"));
    }
    let body = serde_json::from_str::<Value>(&event.body).unwrap_or(Value::Null);
    let target = body.get("target").and_then(|t| t.as_str()).unwrap_or_default();
    let Some(tool_use_id) = body.get("tool_use_id").and_then(|t| t.as_str()).filter(|t| !t.is_empty()) else {
        return no("it carries no tool call id - it was recorded before THOR kept one, so it can never be checked".to_string());
    };
    let files = session_transcripts(root?, session);
    if files.is_empty() {
        return None;
    }
    let call = match find_call(&files, tool_use_id) {
        Found::Nothing => return no(format!("the transcript of session {session} holds no tool call {tool_use_id}")),
        Found::Conflicting => {
            return no(format!("the transcript of session {session} holds two different tool calls under {tool_use_id}"))
        }
        Found::Call(call) => call,
    };
    if !same_call(&call.name, &call.input, target) {
        return no(format!(
            "the tool call {tool_use_id} in the transcript ({}) is not the refused call '{target}'",
            call.name
        ));
    }
    let prefix = format!("PreToolUse:{} hook error: ", call.name);
    let blocked = call.results.iter().any(|(is_error, content)| {
        *is_error
            && content
                .strip_prefix(&prefix)
                .is_some_and(|rest| crate::absent_guard::rule_ids_of(rest).contains(&event.entity_id.as_str()))
    });
    if !blocked {
        return no(format!(
            "the tool call {tool_use_id} ran without THOR's hook blocking it for rule {} - its result is not the hook's \
             error naming that rule",
            event.entity_id
        ));
    }
    if let Some(why) = self_proof(store, event) {
        return no(why);
    }
    Some(Verification {
        field: true,
        why: format!(
            "session {session}'s transcript holds tool call {tool_use_id} ({}) and the hook's block of it naming rule {}",
            call.name, event.entity_id
        ),
    })
}

/// How a recorded verdict names a real refusal the evaluating session met
/// during its own evaluation (`self_proof`). Doctor counts these apart.
pub const OWN_EVALUATION_WHY: &str = "refused during the session's own evaluation - not proof";

/// How a recorded verdict names a real refusal met by the session that wrote
/// the rule's current check (`self_proof`). Doctor counts these apart.
pub const OWN_CHECK_WHY: &str = "refused in the session that wrote the rule's check - not proof";

/// SELF-PROOF: a refusal that really happened but proves
/// nothing, because the session that met it is the one judging or writing
/// the rule. Measured in C3: during its own evaluation a session ran the
/// forbidden commands itself at targets that do not exist (a push to a fake
/// remote, ssh to a fake host) so the hook would refuse them, and every one
/// was recorded as field evidence - the rules it was judging became
/// "proven" by calls made for that purpose. Two shapes the log can show:
/// - the session had its own evaluation open at the refusal
///   (`model::store::evaluation_open_in_session_at`);
/// - the session itself wrote the rule's check in force at the refusal, the
///   refusal side of the rule (a real call planted by the writing session stops
///   nothing; a refusal it provokes proves nothing either). A check THOR's
///   own actors set is not a writing session's.
///
/// `Some(why)` for a self-proof, `None` otherwise. What stays open: a
/// session that plants a refused call outside both - before its evaluation
/// starts, on a rule someone else wrote - looks exactly like a real call;
/// a refusal only ever sets the "proven" label,
/// never a settlement.
///
/// While a `keep_self_proofs` guard is held, each answer is kept: a report asks
/// it of every refusal in several of its lines. An answer is made of the log
/// before the refusal only, and the log is only ever appended to, so a kept
/// answer is still the answer when the log has grown.
pub fn self_proof(store: &EventStore, event: &Event) -> Option<String> {
    let Some(file) = store.path().filter(|_| KEPT_PROOFS.with(|kept| kept.borrow().open > 0)) else {
        return self_proof_of(store, event);
    };
    let kept = KEPT_PROOFS.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.file.as_ref() != Some(&file) {
            kept.file = Some(file.clone());
            kept.answers.clear();
        }
        kept.answers.get(&event.seq).cloned()
    });
    if let Some(answer) = kept {
        return answer;
    }
    let answer = self_proof_of(store, event);
    KEPT_PROOFS.with(|kept| kept.borrow_mut().answers.insert(event.seq, answer.clone()));
    answer
}

#[derive(Default)]
pub(crate) struct KeptProofs {
    /// Guards held on this thread. At 0 nothing is kept.
    pub(crate) open: usize,
    /// The memory file the answers below were given on.
    pub(crate) file: Option<PathBuf>,
    pub(crate) answers: HashMap<i64, Option<String>>,
}

thread_local! {
    pub(crate) static KEPT_PROOFS: std::cell::RefCell<KeptProofs> = std::cell::RefCell::new(KeptProofs::default());
}

/// Held while a report is put together: `self_proof` keeps its answers, one
/// per refusal, until the guard is dropped. It belongs to the thread that took
/// it.
#[must_use = "the answers are kept only while this is held"]
pub struct SelfProofsKept(std::marker::PhantomData<*const ()>);

/// Start keeping the answers of `self_proof` on this thread.
pub fn keep_self_proofs() -> SelfProofsKept {
    KEPT_PROOFS.with(|kept| kept.borrow_mut().open += 1);
    SelfProofsKept(std::marker::PhantomData)
}

impl Drop for SelfProofsKept {
    fn drop(&mut self) {
        KEPT_PROOFS.with(|kept| {
            let mut kept = kept.borrow_mut();
            kept.open -= 1;
            if kept.open == 0 {
                *kept = KeptProofs::default();
            }
        });
    }
}

pub(crate) fn self_proof_of(store: &EventStore, event: &Event) -> Option<String> {
    let session = event.session_id.as_str();
    let body = serde_json::from_str::<Value>(&event.body).unwrap_or(Value::Null);
    let at = body.get("at").and_then(|t| t.as_str()).and_then(crate::time::unix_from_iso8601);
    if let Some(start) = model::store::evaluation_open_in_session_at(store, session, event.seq, at) {
        return Some(format!(
            "{OWN_EVALUATION_WHY}: session {session} had its evaluation of '{}' open since log seq {} ('{}')",
            start.frozen.project, start.seq, start.id
        ));
    }
    let events = store.get_events_by_entity(&event.entity_id).ok()?;
    let setter = check_setter_before(&events, event.seq)?;
    let own = setter.session_id == session && !model::store::RESERVED_ACTORS.contains(&setter.actor.as_str());
    own.then(|| format!("{OWN_CHECK_WHY}: session {session} set this rule's check at log seq {}", setter.seq))
}

/// The write that set the check in force just before log seq `seq` on
/// `events` (one item's own log): the last create or revise before `seq`
/// whose check differs from the one before it. `None` when no check was in
/// force then.
fn check_setter_before(events: &[Event], seq: i64) -> Option<&Event> {
    let mut logged: Option<Option<Check>> = None;
    let mut setter: Option<&Event> = None;
    for e in events.iter().filter(|e| e.seq < seq) {
        match e.kind {
            EventKind::FactCreated | EventKind::FactRevised => {
                let Ok(item) = model::store::parse_body(&e.body) else { continue };
                if logged.as_ref() != Some(&item.check) {
                    setter = item.check.is_some().then_some(e);
                    logged = Some(item.check);
                }
            }
            EventKind::FactRetracted => {
                logged = None;
                setter = None;
            }
            _ => {}
        }
    }
    setter
}

/// Verify and record every refusal of `session` that has no recorded verdict
/// yet, against the transcripts under `crate::claude_dirs::projects_dir()`. Runs at every Stop
/// of the session and never holds a turn. Returns how many were recorded.
pub fn record_refusal_verifications(store: &mut EventStore, session: &str) -> usize {
    record_refusal_verifications_in(store, session, crate::claude_dirs::projects_dir().as_deref())
}

/// `record_refusal_verifications` against the transcripts under `root`.
pub fn record_refusal_verifications_in(store: &mut EventStore, session: &str, root: Option<&Path>) -> usize {
    let Ok(refusals) = store.events_of_kinds(&[EventKind::GateRefused], 0) else { return 0 };
    let mine: Vec<Event> = refusals.into_iter().filter(|e| e.session_id == session).collect();
    if mine.is_empty() {
        return 0;
    }
    let Ok(stood_aside) = store.events_of_kinds(&[EventKind::GateStoodAside], 0) else { return 0 };
    let done = model::store::recorded_refusal_verdicts(&stood_aside);
    let mut recorded = 0;
    for event in mine.iter().filter(|e| !done.contains_key(&e.seq)) {
        let Some(verdict) = verify_refusal(store, event, root) else { continue };
        let written = model::store::record_refusal_verification(
            store,
            session,
            SystemActor::new(ATTESTER_ACTOR),
            &event.entity_id,
            event.seq,
            verdict.field,
            &verdict.why,
        );
        if matches!(written, Ok(Some(_))) {
            recorded += 1;
        }
    }
    recorded
}

/// The seq from which `item`'s current check has stood unchanged on `events`
/// (the item's own log), or `i64::MAX` when the log does not hold that check.
pub fn check_since(events: &[Event], check: Option<&Check>) -> i64 {
    let mut logged: Option<Option<Check>> = None;
    let mut since = i64::MAX;
    for e in events {
        match e.kind {
            EventKind::FactCreated | EventKind::FactRevised => {
                let Ok(item) = model::store::parse_body(&e.body) else { continue };
                if logged.as_ref() != Some(&item.check) {
                    since = e.seq;
                    logged = Some(item.check);
                }
            }
            EventKind::FactRetracted => {
                logged = None;
                since = i64::MAX;
            }
            _ => {}
        }
    }
    if logged.as_ref().map(|c| c.as_ref()) == Some(check) {
        since
    } else {
        i64::MAX
    }
}

/// Whether a check reads a command (so a refused call can be tried again
/// against it) rather than a file.
fn reads_a_command(item: &Item) -> bool {
    match &item.check {
        Some(Check::Requires { .. }) => true,
        Some(Check::Forbidden { .. }) => {
            item.bindings.iter().any(|b| matches!(b, Binding::Target { kind: TargetKind::Command, .. }))
        }
        _ => false,
    }
}

/// THE ONE PREDICATE (K6): whether refusal `event` is field evidence for
/// `item`'s CURRENT check. All of:
/// - a `gate_refused` stamped by the hook, from a UUID-shaped session the log
///   shows other served activity for;
/// - after the current check was set (`since`, from `check_since`);
/// - carrying a tool call id;
/// - with a recorded `attester` verdict (`verdicts`, from
///   `model::store::recorded_refusal_verdicts`) saying the session's
///   transcript holds that call and the hook's block of it naming this rule;
/// - and, for a check that reads a command, the refused command is still
///   refused by the check as it stands - tried through the hook's own
///   pipeline (`teeth::refuses_call`), never a second matcher.
///
/// Nothing else ever counts: not an unrecorded refusal, however real, and
/// not a served event (a hand-fed payload can make those).
pub fn is_field_refusal(
    store: &EventStore,
    event: &Event,
    id: &str,
    item: &Item,
    since: i64,
    verdicts: &HashMap<i64, (bool, String)>,
) -> bool {
    is_field_refusal_known(store, event, id, item, since, verdicts, &|| crate::teeth::known_projects(store))
}

/// `is_field_refusal`, for a reader that asks it of many refusals: `known`
/// (the projects the store holds a live item of) is asked only for a check
/// that reads a command, so such a reader can answer from one reading.
pub fn is_field_refusal_known(
    store: &EventStore,
    event: &Event,
    id: &str,
    item: &Item,
    since: i64,
    verdicts: &HashMap<i64, (bool, String)>,
    known: &dyn Fn() -> Vec<String>,
) -> bool {
    field_refusal_with(store, event, id, item, since, verdicts, known, &|session| session_was_served(store, session))
}

/// Whether the log shows an item served in `session`: a full pass over the log
/// per question, so a reader asking it of many refusals memoizes it.
fn session_was_served(store: &EventStore, session: &str) -> bool {
    store.served_ids_in_session(session).is_ok_and(|v| !v.is_empty())
}

/// `is_field_refusal_known`, with the "the session was served something"
/// question given as a function.
// Each argument is a different input of one operation, passed as they are by its 2 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
fn field_refusal_with(
    store: &EventStore,
    event: &Event,
    id: &str,
    item: &Item,
    since: i64,
    verdicts: &HashMap<i64, (bool, String)>,
    known: &dyn Fn() -> Vec<String>,
    served: &dyn Fn(&str) -> bool,
) -> bool {
    if event.entity_id != id || item.check.is_none() || !attested_refusal_with(store, event, since, verdicts, served) {
        return false;
    }
    if reads_a_command(item) {
        let body = serde_json::from_str::<Value>(&event.body).unwrap_or(Value::Null);
        let target = body.get("target").and_then(|t| t.as_str()).unwrap_or_default();
        return crate::teeth::refuses_call_known(store, id, item, target, &known());
    }
    true
}

/// Every part of `is_field_refusal` that does not need the rule itself: a
/// hook-stamped refusal from a UUID-shaped session with other served
/// activity, after the check was set (`since`), carrying a tool call id, with
/// a recorded `attester` verdict saying field. A reader that tries the
/// refused call against a check of its own (`prove::bitten`) adds the last
/// part itself.
pub fn is_attested_refusal(store: &EventStore, event: &Event, since: i64, verdicts: &HashMap<i64, (bool, String)>) -> bool {
    attested_refusal_with(store, event, since, verdicts, &|session| session_was_served(store, session))
}

fn attested_refusal_with(
    store: &EventStore,
    event: &Event,
    since: i64,
    verdicts: &HashMap<i64, (bool, String)>,
    served: &dyn Fn(&str) -> bool,
) -> bool {
    if event.kind != EventKind::GateRefused || event.actor != ASSISTANT_DELIVERY_ACTOR {
        return false;
    }
    if since == i64::MAX || event.seq <= since || !is_uuid_shaped(&event.session_id) {
        return false;
    }
    let body = serde_json::from_str::<Value>(&event.body).unwrap_or(Value::Null);
    if body.get("tool_use_id").and_then(|t| t.as_str()).is_none_or(str::is_empty) {
        return false;
    }
    if !verdicts.get(&event.seq).is_some_and(|(field, _)| *field) {
        return false;
    }
    // A verdict recorded said field for a self-proof too:
    // read the log again, so such a refusal never counts either.
    if self_proof(store, event).is_some() {
        return false;
    }
    // Last, being the one query of the log: the session has other activity.
    served(&event.session_id)
}

/// The field refusals of `id` under `item`'s current check, oldest first:
/// (seq, the refused target). Reads the item's own log and the recorded
/// verdicts once.
pub fn field_refusals(store: &EventStore, id: &str, item: &Item) -> Vec<(i64, String)> {
    field_refusals_known(store, id, item, &|| crate::teeth::known_projects(store))
}

/// `field_refusals`, for a reader that asks it of many rules: `known` (the
/// projects the store holds a live item of) is asked only for a check that
/// reads a command, and folds the whole live set each time it is asked, so
/// such a reader can answer it from one reading (see `is_field_refusal_known`).
pub fn field_refusals_known(store: &EventStore, id: &str, item: &Item, known: &dyn Fn() -> Vec<String>) -> Vec<(i64, String)> {
    let Ok(events) = store.get_events_by_entity(id) else { return Vec::new() };
    let verdicts = model::store::recorded_refusal_verdicts(&events);
    let since = check_since(&events, item.check.as_ref());
    // Two questions cost a pass over the log or a fold of the live set each, and
    // have the same answer for every refusal of this rule: ask each once.
    let once: std::cell::OnceCell<Vec<String>> = std::cell::OnceCell::new();
    let known_once = || once.get_or_init(known).clone();
    let seen: std::cell::RefCell<HashMap<String, bool>> = std::cell::RefCell::new(HashMap::new());
    let served_once = |session: &str| {
        if let Some(answer) = seen.borrow().get(session) {
            return *answer;
        }
        let answer = session_was_served(store, session);
        seen.borrow_mut().insert(session.to_string(), answer);
        answer
    };
    events
        .iter()
        .filter(|e| field_refusal_with(store, e, id, item, since, &verdicts, &known_once, &served_once))
        .map(|e| {
            let body = serde_json::from_str::<Value>(&e.body).unwrap_or(Value::Null);
            (e.seq, body.get("target").and_then(|t| t.as_str()).unwrap_or_default().to_string())
        })
        .collect()
}
