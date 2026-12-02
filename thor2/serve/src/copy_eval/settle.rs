use super::*;

/// What the drain holds between runs: reports waiting for their attestation,
/// attestations waiting for their report, and the captures already settled
/// (the inbox is at-least-once, so a replayed batch must not file twice).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Pending {
    #[serde(default)]
    pub reports: Vec<InboxOp>,
    #[serde(default)]
    pub attests: Vec<(i64, CopyAttestation)>,
    #[serde(default)]
    pub done: Vec<String>,
}

/// Where the drain keeps `Pending`: beside the store.
pub fn pending_path(db: &Path) -> PathBuf {
    thor_core::sidecar::named_after(db, ".copy-evals.json")
}

/// How many settled captures `Pending` remembers, newest last: enough that a capture the copy
/// sends again after it was settled is still recognised, small enough to keep the file short.
const DONE_KEPT: usize = 500;

/// The session a report is filed under when no attestation names a real one: a label, not a
/// session id, so nothing mistakes it for a transcript to look up.
const UNATTESTED_SESSION: &str = "copy-session";

impl Pending {
    pub fn read(db: &Path) -> Self {
        std::fs::read_to_string(pending_path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn write(&self, db: &Path) -> std::io::Result<()> {
        crate::store_dir::write_always(&pending_path(db), serde_json::to_string(self).unwrap_or_default())
    }

    pub fn is_empty(&self) -> bool {
        self.reports.is_empty() && self.attests.is_empty()
    }
}

/// Whether a captured call is a copy's weekly-check report.
pub fn is_copy_report(op: &InboxOp) -> bool {
    op.tool == "remember" && is_report_filing("remember", &op.args)
}

/// Whether a captured call carries a copy's attestation: the note the copy's
/// Stop asked its session to write (a report tagged `copy-attestation`), or
/// the call a 2.6.2 connector made of a posted one.
pub fn is_copy_attestation(op: &InboxOp) -> bool {
    let tagged = op.args.get("kind").and_then(Value::as_str) == Some("report")
        && op.args.get("tags").and_then(Value::as_array).is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some(ATTESTATION_TAG)));
    op.tool == LEGACY_ATTEST_TOOL || (op.tool == "remember" && tagged)
}

/// What one drain's settling did.
#[derive(Debug, Default)]
pub struct Settled {
    pub lines: Vec<String>,
    pub applied: usize,
    pub not_applied: usize,
    /// Reports that could not be filed at all (kept in the stranded file).
    pub stranded: Vec<InboxOp>,
}

/// Take one captured op into `pending`: a report is held, an attestation is
/// parsed and kept. `Err` when an attestation cannot be read. A capture
/// already settled earlier is skipped with a line.
pub fn absorb(pending: &mut Pending, op: &InboxOp, now: i64) -> Result<String, String> {
    if is_copy_attestation(op) {
        let att = match op.tool == LEGACY_ATTEST_TOOL {
            true => serde_json::from_value(op.args.clone()).map_err(|e| e.to_string()),
            false => CopyAttestation::from_text(op.args.get("text").and_then(Value::as_str).unwrap_or_default()),
        }
        .map_err(|e| format!("copy attestation does not parse: {e}"))?;
        if pending.done.contains(&att.capture_id) || pending.attests.iter().any(|(_, a)| a.capture_id == att.capture_id) {
            return Ok(format!("attestation for capture {} is already known", att.capture_id));
        }
        let line = format!("attestation for report '{}' (capture {}) received", att.report, att.capture_id);
        pending.attests.push((now, att));
        return Ok(line);
    }
    let id = op.args.get("id").and_then(Value::as_str).unwrap_or("?").to_string();
    if pending.done.contains(&op.capture_id) || pending.reports.iter().any(|r| r.capture_id == op.capture_id) {
        return Ok(format!("copy evaluation report '{id}' (capture {}) is already known", op.capture_id));
    }
    pending.reports.push(op.clone());
    Ok(format!("copy evaluation report '{id}' (capture {}) held until its attestation arrives", op.capture_id))
}

/// The log seq of the filing of report `id` when that filing counts (its
/// validator's record is valid), else `None`.
pub(crate) fn counting_filing_seq(store: &EventStore, id: &str) -> Option<i64> {
    crate::eval_filing::current_validation(store, id).filter(|v| v.valid).map(|v| v.report_seq)
}

pub(crate) fn captured_at(op: &InboxOp) -> i64 {
    op.ts.parse().unwrap_or(0)
}

pub(crate) fn report_item(op: &InboxOp) -> Result<Item, String> {
    let text = |key: &str| op.args.get(key).and_then(Value::as_str).map(str::to_string);
    let tags: Vec<String> = op
        .args
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    Ok(Item {
        id: text("id").ok_or("the queued report has no id")?,
        kind: Kind::Report,
        text: text("text").ok_or("the queued report has no text")?,
        bindings: Vec::new(),
        severity: None,
        project: Some(text("project").ok_or("the queued report has no project")?),
        tags,
        expires: text("expires"),
        key: None,
        falsifier: None,
        check: None,
    })
}

/// SETTLE every held report that has its attestation, or has waited too long:
/// verify, then file it on the log (valid or dead, with the reason). Reports
/// still waiting stay in `pending` with one line each. An attestation whose
/// report never came is dropped after the same wait.
pub fn settle(store: &mut EventStore, pending: &mut Pending, now: i64) -> Settled {
    let mut out = Settled::default();
    let mut reports = std::mem::take(&mut pending.reports);
    // EXACTLY ONE REPORT STANDS UNDER AN ID. A session can file the same report
    // id twice (the first filing never got its proof, the second did), so the
    // proven ones settle first, newest capture first: the one that counts is
    // on the log before an unproven or older one is looked at, and that one is
    // then closed as superseded instead of being filed dead on top of it.
    reports.sort_by_key(|op| (!pending.attests.iter().any(|(_, a)| a.capture_id == op.capture_id), std::cmp::Reverse(captured_at(op))));
    for op in reports {
        let id = op.args.get("id").and_then(Value::as_str).unwrap_or("?").to_string();
        let found = pending.attests.iter().position(|(_, a)| a.capture_id == op.capture_id);
        if let Some(seq) = counting_filing_seq(store, &id) {
            if let Some(at) = found {
                pending.attests.remove(at);
            }
            pending.done.push(op.capture_id.clone());
            out.lines.push(format!(
                "SUPERSEDED copy evaluation report '{id}' (capture {}): a report with that id already counts (log seq {seq}), so this one is closed and not filed",
                op.capture_id
            ));
            continue;
        }
        let expired = now - captured_at(&op) > WAIT_FOR_ATTESTATION_SECS;
        let (attestation, verdict) = match (found, expired) {
            (Some(at), _) => {
                let (_, att) = pending.attests.remove(at);
                let verdict = verify(&att, &op);
                (Some(att), verdict)
            }
            (None, true) => (
                None,
                Err("no attestation arrived within 24 hours - the copy's own Stop sends it after reading the session's transcript, so a session that ended before its Stop, or a copy that could not reach the connector, leaves a report nothing vouches for".to_string()),
            ),
            (None, false) => {
                out.lines.push(format!("HELD copy evaluation report '{id}' (capture {}): its attestation has not arrived yet", op.capture_id));
                pending.reports.push(op);
                continue;
            }
        };
        let item = match report_item(&op) {
            Ok(item) => item,
            Err(why) => {
                out.not_applied += 1;
                out.lines.push(format!("LOST copy evaluation report '{id}': {why}"));
                out.stranded.push(op);
                continue;
            }
        };
        let session = attestation.as_ref().map(|a| a.session.clone()).filter(|s| attest::is_uuid_shaped(s)).unwrap_or_else(|| UNATTESTED_SESSION.to_string());
        let lines = machine_lines(attestation.as_ref(), &verdict);
        let filed_at = attestation.as_ref().map(|a| a.attested_at.clone()).filter(|_| verdict.is_ok());
        let filing = model::store::CopyFiling { session: &session, report: &item, machine_lines: &lines, filed_at: filed_at.as_deref(), verdict: verdict.clone() };
        match model::store::file_copy_evaluation(store, &filing) {
            Ok((event, counts)) => {
                out.applied += 1;
                pending.done.push(op.capture_id.clone());
                out.lines.push(match counts {
                    true => format!("OK   copy evaluation report '{id}' filed at log seq {} and COUNTS (attested by the copy's Stop)", event.seq),
                    false => format!(
                        "DEAD copy evaluation report '{id}' filed at log seq {} and does NOT count: {}",
                        event.seq,
                        verdict.err().unwrap_or_default()
                    ),
                });
            }
            Err(e) => {
                out.not_applied += 1;
                out.lines.push(format!("LOST copy evaluation report '{id}': the write gate refused it: {e}"));
                out.stranded.push(op);
            }
        }
    }
    let before = pending.attests.len();
    pending.attests.retain(|(received, _)| now - received <= WAIT_FOR_ATTESTATION_SECS);
    if pending.attests.len() < before {
        out.lines.push(format!("dropped {} attestation(s) whose report never arrived within 24 hours", before - pending.attests.len()));
    }
    for (_, att) in &pending.attests {
        out.lines.push(format!("HELD attestation for report '{}' (capture {}): its report has not arrived yet", att.report, att.capture_id));
    }
    let keep = pending.done.len().saturating_sub(DONE_KEPT);
    pending.done.drain(..keep);
    out
}
