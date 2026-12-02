use super::*;

/// The tag of the queued note that carries an attestation (a Report written
/// with `remember`, never stored as a memory item: the drain reads it).
pub const ATTESTATION_TAG: &str = "copy-attestation";
/// The captured call name a 2.6.2 connector gave an attestation posted to its
/// `/copy/attest` route. Nothing writes it any more; the drain still reads one
/// that is already queued, and the version guard still lets it through.
pub const LEGACY_ATTEST_TOOL: &str = "copy_attest";
/// The format of `CopyAttestation`.
pub const ATTESTATION_VERSION: u32 = 1;
/// How long a held report waits for its attestation before it is filed dead.
pub const WAIT_FOR_ATTESTATION_SECS: i64 = 24 * 3600;
/// How long a project is not asked again after its report was sent: as long as
/// that report covers on the main machine (the weekly rhythm; the daily one
/// while rot is found needs the log, which a copy cannot see, so it is the week).
/// The report travels through a queue, so the copy cannot see it in its own
/// store until a later pull, and must not ask again before the rhythm says so.
pub fn suppress_after_send_secs(cadence: crate::usefulness::EvalCadence) -> i64 {
    crate::usefulness::covers_hours(cadence, false) * 3600
}
/// How many times one turn is held again for a report that is not filed.
pub const MAX_REHOLDS: u32 = 2;
pub(crate) const QUEUED_PREFIX: &str = "queued for the main machine (";
pub(crate) const REPORT_TAG: &str = model::store::EVALUATION_REPORT_TAG;

// ----------------------------------------------------------- the attestation

/// One write of the session that the connector queued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Covered {
    pub tool: String,
    pub id: String,
    pub capture_id: String,
}

/// What the copy's Stop verified about a weekly-check report, from the
/// session's own Claude Code transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyAttestation {
    pub v: u32,
    /// The Claude Code session that filed the report.
    pub session: String,
    pub project: String,
    /// The report's id.
    pub report: String,
    /// The id of the filing tool call in that session's transcript.
    pub tool_use_id: String,
    /// The connector's queue capture id of the filing (its reply names it).
    pub capture_id: String,
    /// `text_digest` of the report text the call carried.
    pub text_sha256: String,
    /// The transcript timestamp of the filing call's result.
    pub attested_at: String,
    /// The other writes of the session the connector queued.
    #[serde(default)]
    pub covered: Vec<Covered>,
    /// `seal_of` the fields above.
    pub seal: String,
}

/// The digest of a report's text, as the attestation and the queued call are
/// compared by.
pub fn text_digest(text: &str) -> String {
    model::store::args_digest(&json!({ "text": text }))
}

impl CopyAttestation {
    pub(crate) fn seal_of(&self) -> String {
        model::store::args_digest(&json!([
            self.v,
            self.session,
            self.project,
            self.report,
            self.tool_use_id,
            self.capture_id,
            self.text_sha256,
            self.attested_at,
            self.covered
        ]))
    }

    /// This attestation with its seal filled in.
    pub fn sealed(mut self) -> Self {
        self.seal = self.seal_of();
        self
    }

    /// The attestation as the text of the note that carries it: one line.
    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// An attestation from the text of a note. The text between the first `{`
    /// and the last `}` is read, so a session that wrapped the line in a code
    /// fence still sends a proof; a changed word still breaks the seal.
    pub fn from_text(text: &str) -> Result<Self, String> {
        let (Some(from), Some(to)) = (text.find('{'), text.rfind('}')) else { return Err("the text holds no attestation".to_string()) };
        serde_json::from_str(&text[from..=to.max(from)]).map_err(|e| e.to_string())
    }
}

/// The replica connector's on-the-spot check of a note tagged
/// `copy-attestation`: the text must be an attestation that still matches its
/// own seal, written under the id and project it names. A session that
/// paraphrased it hears so now, while it can still repeat the call, instead of
/// in a drain report nobody reads.
pub fn check_attestation_note(id: &str, project: Option<&str>, text: &str) -> Result<(), String> {
    let att = CopyAttestation::from_text(text).map_err(|why| {
        format!("REFUSED: a copy-attestation note must carry the attestation THOR printed, copied exactly, as its text ({why}). Nothing was queued; call it again with the text as printed.")
    })?;
    if att.seal != att.seal_of() {
        return Err("REFUSED: this attestation does not match its own seal - a character of it was changed. Nothing was queued; copy the text exactly as THOR printed it and call again.".to_string());
    }
    if id != attestation_id(&att.capture_id) || project != Some(att.project.as_str()) {
        return Err(format!(
            "REFUSED: this attestation belongs under id '{}' and project '{}'. Nothing was queued; call again with those.",
            attestation_id(&att.capture_id),
            att.project
        ));
    }
    Ok(())
}

/// Whether the attestation `att` is the proof of the queued report `op`, and
/// if not, why not - in words for the report's machine section. Nothing here
/// reads a free-text claim: every check compares two values.
pub fn verify(att: &CopyAttestation, op: &InboxOp) -> Result<(), String> {
    if att.v != ATTESTATION_VERSION {
        return Err(format!("its attestation is format {}, this main machine reads format {ATTESTATION_VERSION}", att.v));
    }
    if att.seal != att.seal_of() {
        return Err("its attestation does not match its own seal - it was edited after the copy's Stop wrote it".to_string());
    }
    if !attest::is_uuid_shaped(&att.session) {
        return Err(format!("its attestation names '{}', which is not a Claude Code session id", att.session));
    }
    if att.tool_use_id.trim().is_empty() {
        return Err("its attestation names no tool-use id of the filing call".to_string());
    }
    if att.capture_id != op.capture_id {
        return Err(format!("its attestation names capture {}, the report was queued as capture {}", att.capture_id, op.capture_id));
    }
    let arg = |key: &str| op.args.get(key).and_then(Value::as_str).unwrap_or_default();
    if att.report != arg("id") {
        return Err(format!("its attestation is for report '{}', the queued report is '{}'", att.report, arg("id")));
    }
    if att.project != arg("project") {
        return Err(format!("its attestation is for project '{}', the queued report is for '{}'", att.project, arg("project")));
    }
    if att.text_sha256 != text_digest(arg("text")) {
        return Err("the report text that was queued is not the text the copy's Stop verified (the sha256 of the text differs)".to_string());
    }
    if crate::eval_filing::unix_of_timestamp(&att.attested_at).is_none() {
        return Err(format!("its attestation carries '{}' as the time of the filing, which is not a time", att.attested_at));
    }
    Ok(())
}

/// The lines of the machine section for a copy's report: what the attestation
/// proves, what a copy's evaluation covers, and what it does not. Plain ASCII,
/// no blank line (the section ends at the agent marker).
pub fn machine_lines(att: Option<&CopyAttestation>, verdict: &Result<(), String>) -> String {
    let mut out = String::from(
        "COPY EVALUATION: this report was written in a session on a read-only copy of the memory and reached this log through the connector's queue.\n",
    );
    match (att, verdict) {
        (Some(a), Ok(())) => {
            out.push_str("Attested by the copy's own Stop hook from that session's Claude Code transcript, and matched here:\n");
            out.push_str(&format!("  session: {}\n  filing call (tool use id): {}\n", a.session, a.tool_use_id));
            out.push_str(&format!("  queue capture id: {}\n  report text sha256: {}\n  filed at (transcript time): {}\n", a.capture_id, a.text_sha256, a.attested_at));
            if a.covered.is_empty() {
                out.push_str("Writes this session queued besides the report: none.\n");
            } else {
                out.push_str(&format!("Writes this session queued besides the report ({}; the same drain applied them, its report says how each landed):\n", a.covered.len()));
                for c in &a.covered {
                    out.push_str(&format!("  - {} {} (capture {})\n", c.tool, if c.id.is_empty() { "(no id)" } else { &c.id }, c.capture_id));
                }
            }
        }
        (a, Err(why)) => {
            out.push_str(&format!("DOES NOT COUNT: {why}.\n"));
            if let Some(a) = a {
                out.push_str(&format!("  the attestation named session {} and filing call {}\n", a.session, a.tool_use_id));
            }
        }
        (None, Ok(())) => out.push_str("(no attestation)\n"),
    }
    out.push_str(
        "Not computed for a copy evaluation, because they live on the main machine and stay owed there: the frozen verdict list \
         (a copy keeps no record of which notes fired), the batch and the A4 list, the disputes to verify and the false-block \
         sweep. The main machine's own weekly check and its teeth trial settle those.\n",
    );
    out
}

// ------------------------------------------------------- is this session connected
