use super::*;

/// The actor that records a filing's validation.
pub const EVAL_VALIDATOR_ACTOR: &str = "eval-validator";

// ------------------------------------------------ the validator's record
//
// THE READER OF A FILING. The writer refuses what it can see is a
// side door, but it cannot see the filing call's own lines - they reach the
// transcript only after the call. So the first main-session Stop after a new
// report validates it once (`serve::eval_filing::validate`), from the log and
// Claude Code's transcript only, and records the answer here: ONE
// `gate_stood_aside` by `eval-validator` on the report's id, per filing event.
// Every later reader - the Stop hook's evaluation debt, doctor, the carry of
// THOR's own open points - reads that record, never a live transcript
// (transcripts are deleted after about 30 days).

/// How the verdicts of one evaluation split: on its frozen judgement
/// list by an attested call of the evaluating session (its subagents
/// included) - useful, noise, or skipped - plus attested verdicts of that
/// session on items OFF the list, and verdicts in the window that came in
/// outside an attested THOR call (side doors).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictShares {
    #[serde(default)]
    pub useful: usize,
    #[serde(default)]
    pub noise: usize,
    #[serde(default)]
    pub skipped: usize,
    #[serde(default)]
    pub off_list: usize,
    #[serde(default)]
    pub unattested: usize,
}

/// One subject a valid evaluation filed while THOR's own open point about it
/// was live: `carried` is how many valid evaluations had carried it
/// BEFORE this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarryEntry {
    pub subject: String,
    pub carried: usize,
    pub session: String,
    #[serde(default)]
    pub agent: Option<String>,
}

/// The validator's answer for one filing of one evaluation report, as its
/// record holds it. Fields that are only known for a filing that got far
/// enough to be checked are `None` otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvaluationValidation {
    pub valid: bool,
    /// Why it does not count, in words; empty for a valid one.
    #[serde(default)]
    pub why: String,
    /// The session's transcript is in a shape THOR cannot read: never
    /// valid, and nothing is asked that cannot be filed.
    #[serde(default)]
    pub drift: bool,
    /// The report's id.
    pub report: String,
    /// The log seq of the event that filed it (created it, or newly tagged
    /// or moved it as an evaluation report).
    pub report_seq: i64,
    #[serde(default)]
    pub project: Option<String>,
    /// The session column of the filing event (S).
    pub session: String,
    /// The subagent that made the filing call, when one did.
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub started_seq: Option<i64>,
    #[serde(default)]
    pub filed_seq: Option<i64>,
    /// The transcript timestamp of the filing call's result.
    #[serde(default)]
    pub filed_at: Option<String>,
    /// `machine_block_digest` of the stored machine block.
    #[serde(default)]
    pub machine_sha256: Option<String>,
    #[serde(default)]
    pub verdicts: VerdictShares,
    #[serde(default)]
    pub carry: Vec<CarryEntry>,
}

/// The digest a validator record keeps of a report's machine block
/// (`gate::machine_block`): `hash_event("", block)`, the same SHA-256 based
/// digest `args_digest` uses. A later typo fix below the block leaves it
/// unchanged; any change to the block changes it.
pub fn machine_block_digest(block: &str) -> String {
    thor_core::event_store::hash_event("", block)
}

/// Append the validator's record for one filing: ONE `gate_stood_aside` by
/// `eval-validator` on the report's id, in the filing session's column. Once
/// per filing event: a second record for the same (report, report_seq)
/// appends nothing and returns `Ok(None)` - the first answer is the one every
/// reader uses. Only `eval-validator` writes it.
pub fn record_evaluation_validation(
    store: &mut EventStore,
    actor: SystemActor,
    validation: &EvaluationValidation,
) -> Result<Option<Event>, WriteError> {
    if actor.name() != EVAL_VALIDATOR_ACTOR {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("an evaluation report's validation is recorded by THOR's eval-validator only, not by '{}'", actor.name()),
            fix: "let the Stop hook validate it (serve::eval_filing::validate_new_reports)".to_string(),
        }));
    }
    if evaluation_validation_of(store, &validation.report, validation.report_seq).is_some() {
        return Ok(None);
    }
    let name = fence(store, actor.into(), &validation.report)?;
    let body = serde_json::to_string(validation).map_err(WriteError::Serialize)?;
    let session = validation.session.as_str();
    store
        .append_event(session, session, name, EventKind::GateStoodAside, &validation.report, None, &body)
        .map(Some)
        .map_err(WriteError::Store)
}

/// A weekly-check report written in a session on a read-only COPY, ready to be
/// filed on the main log by the drain (`file_copy_evaluation`).
pub struct CopyFiling<'a> {
    /// The copy's Claude Code session (the filing event's session column).
    pub session: &'a str,
    /// The report as the copy wrote it: Report kind, the evaluation-report tag,
    /// its project, the writer's own text.
    pub report: &'a Item,
    /// What THOR composed for the machine section from the copy's attestation,
    /// below its header line (plain lines, no section marker).
    pub machine_lines: &'a str,
    /// The transcript timestamp of the filing call's result, from the
    /// attestation; `None` when the attestation named none.
    pub filed_at: Option<&'a str>,
    /// `Ok` when the attestation matched the queued report, else the reason
    /// the report does not count.
    pub verdict: Result<(), String>,
}

/// FILE A COPY'S WEEKLY-CHECK REPORT on the main log. The report is stored as an
/// ordinary evaluation report whose machine section is the one THOR composed
/// from the copy's attestation (`CopyFiling::machine_lines`), and the
/// validator's record is written at once - valid when the attestation matched,
/// else with the reason - so the Stop's own validator, which could only call
/// it "not attested", never judges it. A filing that fails the write gate
/// (a taken id, a report with no project) writes nothing, not even a record.
pub fn file_copy_evaluation(store: &mut EventStore, filing: &CopyFiling<'_>) -> Result<(Event, bool), WriteError> {
    if !gate::is_evaluation_report(filing.report) {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: "a copy's weekly-check report must be a Report carrying the evaluation-report tag".to_string(),
            fix: "queue it again with kind report and the evaluation-report tag".to_string(),
        }));
    }
    if gate::names_a_section_header(&filing.report.text) {
        return Err(WriteError::Refused(typed_header_refusal()));
    }
    // The copy's report is judged on the main log as it stands: the machine section and the
    // validator's record both name the tip as the start and the filing position, because a
    // copy's evaluation has no start record of its own on this log.
    let tip = store.log_tip().map_err(|e| WriteError::Store(e.into()))?;
    let block = format!(
        "{}\n{}\n\n{}\n",
        gate::machine_section_begin(tip, tip),
        filing.machine_lines.trim_end(),
        gate::AGENT_SECTION_BEGIN
    );
    let actor = SystemActor::new(EVAL_VALIDATOR_ACTOR);
    let event = declare_gated(
        store,
        filing.session,
        filing.session,
        WriteActor::System(actor),
        filing.report,
        None,
        None,
        None,
        None,
        None,
        Some(&block),
    )?;
    let record = EvaluationValidation {
        valid: filing.verdict.is_ok(),
        why: filing.verdict.clone().err().unwrap_or_default(),
        drift: false,
        report: filing.report.id.clone(),
        report_seq: event.seq,
        project: filing.report.project.clone(),
        session: filing.session.to_string(),
        agent: None,
        started_seq: Some(tip),
        filed_seq: Some(tip),
        filed_at: filing.filed_at.map(str::to_string),
        machine_sha256: Some(machine_block_digest(&block)),
        verdicts: VerdictShares::default(),
        carry: Vec::new(),
    };
    record_evaluation_validation(store, actor, &record)?;
    Ok((event, record.valid))
}

/// Every validator record on the log, oldest first, as (record seq,
/// validation): the first one per filing (report, report_seq) only. Reads
/// the validator's own events alone. Empty on an unreadable log - then
/// nothing counts as a valid evaluation, which asks more, never less.
pub fn evaluation_validations(store: &EventStore) -> Vec<(i64, EvaluationValidation)> {
    let Ok(events) = store.events_of_kinds_by_actor(&[EventKind::GateStoodAside], EVAL_VALIDATOR_ACTOR) else {
        return Vec::new();
    };
    let mut seen: HashSet<(String, i64)> = HashSet::new();
    events
        .iter()
        .filter_map(|e| serde_json::from_str::<EvaluationValidation>(&e.body).ok().map(|v| (e.seq, v)))
        .filter(|(_, v)| seen.insert((v.report.clone(), v.report_seq)))
        .collect()
}

/// The validator's record for the filing of `report` at log seq
/// `report_seq`, when one was written.
pub fn evaluation_validation_of(store: &EventStore, report: &str, report_seq: i64) -> Option<EvaluationValidation> {
    let events = store.get_events_by_entity(report).ok()?;
    events
        .iter()
        .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == EVAL_VALIDATOR_ACTOR)
        .filter_map(|e| serde_json::from_str::<EvaluationValidation>(&e.body).ok())
        .find(|v| v.report_seq == report_seq)
}

/// The event that FILED `report_id` - the last write that made it an
/// evaluation report of its project (created it, or newly tagged it, or
/// moved it to another project) - with the item as that event wrote it.
pub fn filing_event(store: &EventStore, report_id: &str) -> Option<(Event, Item)> {
    let events = store.get_events_by_entity(report_id).ok()?;
    let mut before: Option<Item> = None;
    let mut filing: Option<(Event, Item)> = None;
    for event in events.iter().filter(|e| matches!(e.kind, EventKind::FactCreated | EventKind::FactRevised | EventKind::FactSuperseded)) {
        let Ok(item) = parse_body(&event.body) else { continue };
        let files = match &before {
            None => gate::is_evaluation_report(&item),
            Some(prev) => gate::newly_filed_as_evaluation(prev, &item),
        };
        if files {
            filing = Some((event.clone(), item.clone()));
        }
        before = Some(item);
    }
    filing
}

/// The newest of `validations` (valid ones only, already filtered by the caller) that still
/// counts. Newest first, so the check of a report's history stops at the first hit.
fn newest_that_still_counts(store: &EventStore, mut valid: Vec<EvaluationValidation>) -> Option<EvaluationValidation> {
    valid.sort_by_key(|v| std::cmp::Reverse(v.report_seq));
    valid.into_iter().find(|v| validation_still_counts(store, v))
}

/// THE ONE READER OF "THIS PROJECT'S EVALUATION": the newest VALID validator
/// record of `project` whose report is still live, is still an evaluation
/// report of that project, still files at the same event, and whose machine
/// block still has the digest the validator recorded - so a later typo fix
/// below the block keeps it, and anything that changes the block drops it.
/// Lives in the model so the signals window of a new evaluation
/// (`frozen_now`) starts at the same report the Stop counts.
pub fn newest_valid_evaluation(store: &EventStore, project: Option<&str>) -> Option<EvaluationValidation> {
    let project = project?;
    let valid = evaluation_validations(store)
        .into_iter()
        .map(|(_, v)| v)
        .filter(|v| v.valid && v.project.as_deref() == Some(project))
        .collect();
    newest_that_still_counts(store, valid)
}

pub(super) fn validation_still_counts(store: &EventStore, v: &EvaluationValidation) -> bool {
    let Ok(item) = show(store, &v.report) else { return false };
    if !gate::is_evaluation_report(&item) || item.project != v.project {
        return false;
    }
    if filing_event(store, &v.report).map(|(e, _)| e.seq) != Some(v.report_seq) {
        return false;
    }
    let digest = gate::machine_block(&item.text).map(machine_block_digest);
    digest.is_some() && digest == v.machine_sha256
}

/// The filing seq of the project's newest report that COUNTS, `0` when none
/// does. This, not the newest report of any validity, is where a new
/// evaluation's window of signals, disputes and fired rules starts: a dead
/// report (version skew, not attested) covered nothing, so its refusals and
/// skew events must reach the next report that counts.
pub fn newest_counting_evaluation_seq(store: &EventStore, project: Option<&str>) -> i64 {
    newest_valid_evaluation(store, project).map_or(0, |v| v.report_seq)
}

/// The filing seq of the newest report that COUNTS, of any project; `0` when
/// none does. THOR's own health (hook failures, version skew) belongs to the
/// machine, so an evaluation of any project that counted has listed what came
/// before it.
pub fn newest_counting_evaluation_seq_of_any_project(store: &EventStore) -> i64 {
    let valid = evaluation_validations(store).into_iter().map(|(_, v)| v).filter(|v| v.valid).collect();
    newest_that_still_counts(store, valid).map_or(0, |v| v.report_seq)
}

/// One valid evaluation that carried an open point about a subject: who
/// filed it, when, and which report it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carrier {
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The transcript timestamp of that filing call's result.
    pub filed_at: String,
    pub report: String,
}

/// Every VALID evaluation filing of `project` at whose filing THOR's own
/// open point about `subject` was live, from the validator's records at
/// or before log seq `until`, oldest first. Counted per SUBJECT, never per
/// point: a point that is closed and re-opened, or retracted and written
/// again, keeps its carry. The store-wide point of the rules with no project
/// is carried by every project's valid
/// evaluations together - one carry, counted once - so `project` is not read
/// for it.
pub fn carriers_of(store: &EventStore, project: &str, subject: &str, until: i64) -> Vec<Carrier> {
    let project = (subject != GLOBAL_RULES_SUBJECT).then_some(project);
    carriers_in(&evaluation_validations(store), project, subject, until)
}

/// `carriers_of` over validator records already read; `project: None` counts the filings of
/// every project.
fn carriers_in(validations: &[(i64, EvaluationValidation)], project: Option<&str>, subject: &str, until: i64) -> Vec<Carrier> {
    validations
        .iter()
        .filter(|(seq, v)| *seq <= until && v.valid && project.is_none_or(|p| v.project.as_deref() == Some(p)))
        .filter_map(|(_, v)| {
            let entry = v.carry.iter().find(|c| c.subject == subject)?;
            Some(Carrier {
                session: entry.session.clone(),
                agent: entry.agent.clone(),
                filed_at: v.filed_at.clone().unwrap_or_default(),
                report: v.report.clone(),
            })
        })
        .collect()
}

/// How many VALID evaluation filings of `project` carried an open point about
/// `subject`, at or before log seq `until` (`carriers_of`).
pub fn carried_by_valid_evaluations(store: &EventStore, project: &str, subject: &str, until: i64) -> usize {
    carriers_of(store, project, subject, until).len()
}

/// The carrying sessions in words, "session S1 on <date> (agent a1)", each with
/// the date its filing was written. Past `CARRIERS_NAMED` carriers it gives the
/// count and names only the last ones ("127 valid evaluation(s), the last 3:
/// session ..."), so the open point's text and doctor's owner queue line do not
/// grow with every evaluation.
pub fn carriers_in_words(carriers: &[Carrier]) -> String {
    let one = |c: &Carrier| {
        let agent = c.agent.as_deref().map(|a| format!(" (agent {})", plain(a))).unwrap_or_default();
        let date = c.filed_at.get(..10).unwrap_or(c.filed_at.as_str());
        format!("{}{agent} on {}", plain(&c.session), plain(date))
    };
    let shown = carriers.len().saturating_sub(CARRIERS_NAMED);
    let named = carriers.iter().skip(shown).map(one).collect::<Vec<_>>().join(", ");
    match shown {
        0 => format!("session {named}"),
        _ => format!("{} valid evaluation(s), the last {CARRIERS_NAMED}: session {named}", carriers.len()),
    }
}

/// How many carrying evaluations the start note names (`carriers_compact`).
pub const CARRIERS_NAMED: usize = 3;

/// `carriers_in_words` for the start note, where a long owner queue must not
/// push the lists the session acts on out of the size Claude Code shows:
/// how many valid evaluations carried the subject, then the last
/// `CARRIERS_NAMED` of them by the first eight characters of their session and
/// their date. The point's own text (`get`) names the last ones too.
pub fn carriers_compact(carriers: &[Carrier]) -> String {
    format!("carried by {} valid evaluation(s), {}", carriers.len(), carriers_last(carriers))
}

/// The last carriers in words ("the last 3: session S1 S2"): the machine
/// section's owner-queue line gives the count itself and names only these.
pub(super) fn carriers_last(carriers: &[Carrier]) -> String {
    let one = |c: &Carrier| {
        let date = c.filed_at.get(..10).unwrap_or(c.filed_at.as_str());
        format!("{} on {}", short_session(&c.session), plain(date))
    };
    let last: Vec<String> = carriers.iter().rev().take(CARRIERS_NAMED).rev().map(one).collect();
    format!("the last {}: session {}", last.len(), last.join(", "))
}

/// How many of THOR's own open points of one project may wait on the owner
/// before his own session is told so at its start. Nothing is ever
/// refused over it.
pub const OPEN_POINTS_OWNER_BUDGET: usize = 8;

/// THOR's own open points of `project` that wait on the OWNER: live,
/// and their subject carried by at least one valid evaluation. Each comes
/// with its carriers, oldest first.
pub fn owner_queue(store: &EventStore, project: &str) -> anyhow::Result<Vec<(OpenPoint, Vec<Carrier>)>> {
    let validations = evaluation_validations(store);
    Ok(open_points(store, Some(project))?
        .into_iter()
        .filter(|p| p.machine)
        .filter_map(|p| {
            let subject = p.subject.as_deref()?;
            let by_project = (subject != GLOBAL_RULES_SUBJECT).then_some(project);
            let carriers = carriers_in(&validations, by_project, subject, i64::MAX);
            (!carriers.is_empty()).then_some((p, carriers))
        })
        .collect())
}

/// THOR's own store-wide open points that wait on the owner: the
/// one point of the rules with no project, when it is live and a valid
/// evaluation of any project was filed while it held. Counted once, here,
/// and against no project's `OPEN_POINTS_OWNER_BUDGET`.
pub fn store_wide_owner_queue(store: &EventStore) -> anyhow::Result<Vec<(OpenPoint, Vec<Carrier>)>> {
    let points: Vec<OpenPoint> =
        open_points(store, None)?.into_iter().filter(|p| p.machine && p.subject.as_deref() == Some(GLOBAL_RULES_SUBJECT)).collect();
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let carriers = carriers_in(&evaluation_validations(store), None, GLOBAL_RULES_SUBJECT, i64::MAX);
    if carriers.is_empty() {
        return Ok(Vec::new());
    }
    Ok(points.into_iter().map(|p| (p, carriers.clone())).collect())
}

/// The line that opens the owner's own session start - and doctor, and a
/// filing's receipt - when more of THOR's open points of `project` wait on
/// him than `OPEN_POINTS_OWNER_BUDGET`. `None` within the budget.
pub fn owner_queue_banner(project: &str, waiting: usize) -> Option<String> {
    (waiting > OPEN_POINTS_OWNER_BUDGET).then(|| {
        format!(
            "[THOR] {waiting} open points wait on YOU in {project} (budget {OPEN_POINTS_OWNER_BUDGET}) - each one says \
             what to do, step by step"
        )
    })
}
