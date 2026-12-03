use super::*;

/// The start of every reason a report that is not an attested THOR call does
/// not count.
pub const NOT_ATTESTED: &str = "not filed through an attested THOR tool call";

/// Why a report filed before THOR checked filings does not count, in the words
/// a reader needs: such a report never counts, but it was not written by
/// another program. A stored report that carries no stamp and predates the
/// first checked filing is still described with these words, so it is not
/// called "written by another program (the command line, a repair tool or an
/// older build)".
pub const FILED_BEFORE_CHECKS: &str = "filed before THOR 2.5 checked filings; does not count after the upgrade";

/// The log seq of the first write THOR's attester ever verified as an
/// attested THOR call - where checked filings began on this store. `None`
/// while there is none.
pub fn first_checked_write_seq(store: &EventStore) -> Option<i64> {
    let events = store.events_of_kinds(&[EventKind::GateStoodAside], 0).ok()?;
    model::store::recorded_write_verdicts(&events).into_iter().filter(|(_, v)| v.attested).map(|(seq, _)| seq).min()
}

/// Whether `event`, a filing with no stamp of THOR's tool server, came before
/// checked filings began (`first_checked_write_seq`).
pub(crate) fn filed_before_checks(store: &EventStore, event: &Event) -> bool {
    model::store::att_of(&event.body).is_none() && first_checked_write_seq(store).is_none_or(|first| event.seq < first)
}

/// The reason a validator record gives, in today's words: for a report filed before checked
/// filings began it says
/// `FILED_BEFORE_CHECKS` instead of "written by another program".
pub fn why_in_words(store: &EventStore, v: &EvaluationValidation) -> String {
    let unstamped = v.why.starts_with(NOT_ATTESTED) && v.why.contains("carries no stamp of THOR's tool server");
    if unstamped && !v.why.contains(FILED_BEFORE_CHECKS) && first_checked_write_seq(store).is_none_or(|first| v.report_seq < first) {
        return before_checks_words();
    }
    v.why.clone()
}

/// The full reason for a report filed before checked filings began.
pub(crate) fn before_checks_words() -> String {
    format!("{NOT_ATTESTED} (it carries no stamp of THOR's tool server: {FILED_BEFORE_CHECKS})")
}

/// A report that counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Valid {
    pub session: String,
    pub agent: Option<String>,
    pub started_seq: i64,
    pub filed_seq: i64,
    pub filed_at: String,
    pub machine_sha256: String,
}

/// The validator's answer for one filing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Validation {
    Valid(Valid),
    Invalid(String),
    /// The session's transcript is in a shape THOR cannot read.
    Drift(String),
    /// Not decidable yet - the filing call has no result on disk, or a write
    /// of its window is not verified yet. Nothing is recorded; a later Stop
    /// asks again.
    Pending(String),
}

/// Everything `validate` found, for the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub validation: Validation,
    pub record: Option<EvaluationValidation>,
}

/// THE VALIDATOR (see this module's doc comment): whether the filing of
/// evaluation report `report_id` counts, from the log and the transcripts
/// under `transcripts_root` only. Writes nothing.
pub fn validate(store: &EventStore, report_id: &str, transcripts_root: Option<&Path>) -> Validation {
    check(store, report_id, transcripts_root).validation
}

/// `validate`, with the record it would write.
pub fn check(store: &EventStore, report_id: &str, root: Option<&Path>) -> Checked {
    let Some((event, filed)) = filing_event(store, report_id) else {
        let why = format!("no event on the log files '{report_id}' as an evaluation report");
        return Checked { validation: Validation::Invalid(why), record: None };
    };
    let mut record = EvaluationValidation {
        valid: false,
        why: String::new(),
        drift: false,
        report: report_id.to_string(),
        report_seq: event.seq,
        project: filed.project.clone(),
        session: event.session_id.clone(),
        agent: None,
        started_seq: None,
        filed_seq: None,
        filed_at: None,
        machine_sha256: None,
        verdicts: VerdictShares::default(),
        carry: Vec::new(),
    };
    let validation = judge(store, &event, &filed, root, &mut record);
    match &validation {
        Validation::Valid(valid) => {
            record.valid = true;
            record.agent = valid.agent.clone();
        }
        Validation::Invalid(why) => record.why = why.clone(),
        Validation::Drift(why) => {
            record.why = why.clone();
            record.drift = true;
        }
        Validation::Pending(_) => return Checked { validation, record: None },
    }
    Checked { validation, record: Some(record) }
}

pub(crate) fn judge(store: &EventStore, event: &Event, filed: &Item, root: Option<&Path>, record: &mut EvaluationValidation) -> Validation {
    let invalid = |why: String| Validation::Invalid(why);
    // A report THOR filed itself for an evaluation with nothing on any list:
    // no tool call and no transcript, so it is judged on the log alone.
    if event.actor == model::store::EVAL_MACHINE_ACTOR {
        return judge_machine_filed(store, event, filed, record);
    }
    // The filing is a THOR call at all: a stamp, a tool call id, a Claude Code session.
    let claim = match attest::claim_of(event) {
        Ok(claim) => claim,
        Err(_) if filed_before_checks(store, event) => return invalid(before_checks_words()),
        Err(why) => return invalid(format!("{NOT_ATTESTED} ({why})")),
    };
    if !matches!(event.kind, EventKind::FactCreated | EventKind::FactRevised) {
        return invalid(format!("{NOT_ATTESTED} (log seq {} is no remember or revise)", event.seq));
    }
    let session = event.session_id.clone();
    let files = root.map(|root| attest::session_transcripts(root, &session)).unwrap_or_default();
    if files.is_empty() {
        return invalid(format!(
            "the session's transcript is gone - no transcript file of session {session} is on this machine, so its \
             filing call cannot be checked"
        ));
    }
    if filing_call_unreadable(&files) {
        return Validation::Drift(format!(
            "session {session}'s transcript is larger than 64 KB and holds no tool call in a shape THOR can read"
        ));
    }
    // The three attestation lines: the recorded verification when this Stop (or an
    // earlier one) wrote it, else read now.
    let recorded = store.get_events_by_entity(&event.entity_id).ok().and_then(|events| {
        model::store::recorded_write_verdicts(&events).remove(&event.seq)
    });
    let agent = match recorded {
        Some(verdict) if verdict.attested && verdict.session == session => verdict.agent_id,
        Some(verdict) if verdict.attested => {
            return invalid(format!("{NOT_ATTESTED} of its own session (verified for session {})", verdict.session))
        }
        Some(verdict) => return invalid(format!("{NOT_ATTESTED} ({})", verdict.why)),
        None => match attest::verify_write(event, root) {
            None => return Validation::Pending("the filing call has no result in the transcript yet".to_string()),
            Some(WriteAttestation::Unattested(why)) => return invalid(format!("{NOT_ATTESTED} ({why})")),
            Some(WriteAttestation::Attested { agent_id, .. }) => agent_id,
        },
    };
    record.agent = agent.clone();
    // filed_at: the transcript timestamp of the filing call's result.
    let filed_at = match attest::find_call(&files, &claim.tool_use_id) {
        Found::Call(call) => {
            call.result_times.iter().find(|(text, _)| attest::names_seq(text, event.seq)).map(|(_, at)| at.clone())
        }
        _ => None,
    };
    let Some(filed_at) = filed_at.filter(|at| unix_of_timestamp(at).is_some()) else {
        return invalid(format!(
            "the result of its filing call ({}) carries no timestamp in session {session}'s transcript, so when it was \
             filed cannot be read",
            claim.tool_use_id
        ));
    };
    record.filed_at = Some(filed_at.clone());
    // The machine block names N and F; the start record of (S, project)
    // at N, as the log stood at F.
    let Some(block) = model::gate::machine_block(&filed.text) else {
        return invalid(
            "its text carries no machine section written by THOR, so it never went through THOR's filing gate".to_string(),
        );
    };
    let digest = model::store::machine_block_digest(block);
    record.machine_sha256 = Some(digest.clone());
    let Some((n, f)) = model::gate::machine_section_range(&filed.text) else {
        return invalid("its machine section names no log positions".to_string());
    };
    record.started_seq = Some(n);
    record.filed_seq = Some(f);
    if !(n < f && f < event.seq) {
        return invalid(format!(
            "its machine section names log positions {n} to {f}, which do not both come before its own filing at log \
             seq {}",
            event.seq
        ));
    }
    let project = filed.project.clone().unwrap_or_default();
    let Ok(at_filing) = store.truncated_copy(f) else {
        return Validation::Pending("the log could not be read as it stood at the filing".to_string());
    };
    let start = model::store::evaluation_starts_of_session(&at_filing, &session)
        .into_iter()
        .filter(|s| s.frozen.project == project && s.frozen.started_seq == n)
        .max_by_key(|s| s.seq);
    let Some(start) = start else {
        return invalid(format!(
            "no evaluation of '{project}' by session {session} started at log position {n} - THOR's log holds no start \
             record for it"
        ));
    };
    let void_now = model::store::evaluation_starts_of_session(store, &session)
        .into_iter()
        .find(|s| s.id == start.id)
        .and_then(|s| s.frozen.void);
    if let Some(void) = start.frozen.void.clone().or(void_now) {
        return invalid(format!(
            "its evaluation '{}' is void: '{}' was changed at log seq {} outside an attested THOR call of it ({})",
            start.id, void.id, void.seq, void.door
        ));
    }
    if !start_note_shown(&files, &start) {
        return invalid(format!(
            "the start note of '{}' is not in session {session}'s transcript - no Stop ask, typed command or skill call \
             of this session showed it the lists the report is held to",
            start.id
        ));
    }
    // Writes outside the evaluation window, judged by every verification on the log now.
    let written = match model::store::frozen_writes_judged(store, &start, Some(f), None) {
        Ok(written) => written,
        Err(error) => return Validation::Pending(format!("the writes of its window cannot be read yet ({error})")),
    };
    if let Some(outside) = written.outside.first() {
        return invalid(format!(
            "'{}' was changed at log seq {} outside an attested THOR call of this evaluation ({}) - an evaluation whose \
             list was changed behind it cannot count",
            outside.id, outside.seq, outside.door
        ));
    }
    if let Some((id, seq)) = written.pending.first() {
        return Validation::Pending(format!("the write to '{id}' at log seq {seq} is not verified yet"));
    }
    // The machine block, byte for byte.
    let expected = format!(
        "{}\n\n{}\n",
        model::store::render_machine_section(&at_filing, &start, f),
        model::gate::AGENT_SECTION_BEGIN
    );
    if block != expected {
        // A section of another renderer revision differs in bytes for a reason
        // that is nobody's edit: the tool server that wrote it was built from
        // another THOR than this checker. Never turned into a pass.
        let theirs = model::gate::machine_renderer_of(&filed.text);
        let ours = model::gate::MACHINE_RENDERER_REV;
        if theirs != Some(ours) {
            let theirs = theirs.map_or("none (before the header carried one)".to_string(), |rev| rev.to_string());
            return invalid(format!(
                "{}: its machine section was rendered by format {theirs}, this checker reads format {ours} - restart \
                 Claude so the tool server is the current one, and file again; nothing was edited",
                model::store::SKEW_WHY
            ));
        }
        let line = block.lines().zip(expected.lines()).position(|(a, b)| a != b).unwrap_or_else(|| block.lines().count().min(expected.lines().count())) + 1;
        return invalid(format!(
            "its machine section is not the one THOR derives from the log for seq {n} to {f} - it was edited, or written \
             past the filing gate; it first differs at line {line} of its machine section"
        ));
    }
    // The filing gate, run again on the log as it stood at F.
    let ctx = FilingContext::new(model::store::INFLIGHT_SEEN, start.clone());
    if let Some(refusal) = model::store::evaluation_filing_refusal(&at_filing, filed, ctx.as_ref()) {
        return invalid(format!(
            "the filing gate, run again on the log as it stood at seq {f}, refuses it: {}",
            refusal.problem
        ));
    }
    record.verdicts = shares(&at_filing, &start, f, &project);
    record.carry = match carry(store, &at_filing, &start, &project, &session, agent.as_deref()) {
        Ok(entries) => entries,
        Err(error) => return Validation::Pending(format!("the open points it held cannot be read yet ({error})")),
    };
    Validation::Valid(Valid {
        session,
        agent,
        started_seq: n,
        filed_seq: f,
        filed_at,
        machine_sha256: digest,
    })
}

/// The one sentence a report THOR filed itself carries below its machine section.
pub const MACHINE_FILED_LINE: &str =
    "THOR filed this report itself: nothing was on any list of this evaluation, so no session was held for it.";

/// THE EMPTY EVALUATION, SETTLED BY THOR. When `start` has nothing on any list
/// and every signal is quiet (`eval_session::nothing_to_do`), file its report
/// here, without a turn: a Report by `eval-machine` holding the machine section
/// as the log stands and `MACHINE_FILED_LINE`, then validated and recorded like
/// any filing, so the clock and the owner's-message window advance as a report
/// that counts does. `None` when anything is on a list (the existing ask
/// stays) or the report did not validate.
pub fn settle_empty_evaluation(store: &mut EventStore, start: &EvaluationStart) -> Option<EvaluationValidation> {
    if !crate::eval_session::nothing_to_do(&start.frozen) {
        return None;
    }
    let f = store.get_next_seq().ok()? - 1;
    let section = model::store::render_machine_section(store, start, f);
    let id = crate::eval_session::free_report_id_now(store, &start.frozen);
    let item = Item {
        id: id.clone(),
        kind: model::item::Kind::Report,
        text: format!("{section}\n\n{}\n{MACHINE_FILED_LINE}\n", model::gate::AGENT_SECTION_BEGIN),
        bindings: vec![],
        severity: None,
        project: Some(start.frozen.project.clone()),
        tags: vec![model::store::EVALUATION_REPORT_TAG.to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    model::store::record_machine_filed_report(store, SystemActor::new(model::store::EVAL_MACHINE_ACTOR), &start.frozen.session, &item).ok()?;
    let record = check(store, &id, None).record?;
    record_validation(store, &record)?;
    if !record.valid {
        return None;
    }
    crate::said::advance_for_valid(store, &record);
    Some(record)
}

/// For tests: write `item` as THOR itself would, past `settle_empty_evaluation`'s
/// own conditions, to see what the validator makes of it.
#[cfg(test)]
pub(crate) fn file_as_thor_for_test(store: &mut EventStore, session: &str, item: &Item) {
    model::store::record_machine_filed_report(store, SystemActor::new(model::store::EVAL_MACHINE_ACTOR), session, item).unwrap();
}
