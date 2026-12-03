use super::*;

/// What a copy remembers about its weekly checks, in `copy-eval.json` beside
/// the store. Written directly, not through `store_dir::write`: the copy's
/// directory is held read-only for every other state file, and this one is
/// the copy's own (it never travels and the main machine never reads it).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyEvalState {
    #[serde(default)]
    pub asks: BTreeMap<String, Ask>,
}

/// One weekly check asked of one session in one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub session: String,
    pub asked_unix: i64,
    #[serde(default)]
    pub holds: u32,
    /// When the session was handed the call that sends the proof of its
    /// report (held for once, never again for the same ask).
    #[serde(default)]
    pub sent_unix: Option<i64>,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub gave_up: bool,
}

/// How long an ask made by another session of the project keeps this session from asking too.
const OTHER_SESSION_ASK_SECS: i64 = 1800;

pub fn state_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "copy-eval.json")
}

pub fn read_state(db: &Path) -> CopyEvalState {
    std::fs::read_to_string(state_path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Changes the state under the file's lock, so two Stops of different sessions never overwrite
/// each other's ask. The file is written while the copy's folder is held (the hook holds it for
/// the whole run). Errors when the file cannot be read or written, or the lock was not taken.
pub(crate) fn update_state<R>(db: &Path, change: impl FnOnce(&mut CopyEvalState) -> R) -> std::io::Result<R> {
    crate::store_dir::update_json_always(&state_path(db), change)
}

/// What the Stop says when the ask it would hold on could not be recorded: holding on it would
/// repeat at every Stop, so nothing is held.
fn unrecorded(project: &str, why: &std::io::Error) -> CopyStop {
    CopyStop::Say(format!("[THOR] The weekly check of '{project}' could not be recorded on this machine ({why}), so nothing is held for it."))
}

// ------------------------------------------------------------- the copy's Stop

/// What the copy's Stop decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyStop {
    /// Hold the turn with this ask.
    Ask(String),
    /// Hold nothing; say this one line.
    Say(String),
    Quiet,
}

/// The first free report id of `project` on the day of `now`, read from the
/// copy's own store; the plain `eval-<project>-<date>` when it cannot be read.
pub(crate) fn report_id_now(db: &Path, project: &str, now: i64) -> String {
    let date: String = crate::time::iso8601_from_unix(now).chars().take(10).collect();
    match crate::store_dir::open_existing(db) {
        Ok(store) => model::store::free_evaluation_report_id(&store, project, &date),
        Err(_) => format!("eval-{project}-{date}"),
    }
}

pub(crate) fn ask_text(project: &str, report_id: &str) -> String {
    format!(
        "[THOR] The weekly check of '{project}' is due. This machine runs a read-only copy of the memory, so the report is filed \
         through the connector (the 'thor' tool server), which queues it for the main machine. Tell the owner in one plain sentence \
         what you are about to do; nothing is needed from them. Then, in this turn:\n\
         1. Judge what this session used from the memory. For each note that helped, call mcp__thor__mark with its id; for one that \
         did not belong where it fired, call it with noise true. Correct a note that is wrong with mcp__thor__revise, and remove one \
         that is simply gone with mcp__thor__retract (a reason is required). All of these are queued for the main machine. A copy \
         keeps no record of which notes fired, so judge from what you saw in this session; if you cannot honestly judge one, leave it.\n\
         2. File the report with the THOR tool and only with it: mcp__thor__remember(id: \"{report_id}\", kind: \"report\", \
         project: \"{project}\", tags: [\"evaluation-report\"], text: your own summary in plain words - what you judged, what you \
         corrected, and anything that chafed). Do not write a machine section; the main machine adds it.\n\
         3. End the turn once. THOR then checks the filing against this session's own transcript and hands you one more call to \
         make: the proof of the filing, for the main machine. Make that call and end the turn again; the report counts when the main \
         machine has applied the queue, within the hour.\n\
         The parts of an evaluation that live on the main machine (the frozen verdict list, the batch of rules for the teeth trial, \
         the disputes and the false-block sweep) are not part of an evaluation made here: they stay owed there and its own weekly \
         check settles them."
    )
}

pub(crate) fn rehold_text(project: &str, report_id: &str, left: u32) -> String {
    format!(
        "[THOR] The weekly-check report of '{project}' is not filed yet. File it now with mcp__thor__remember (kind report, project \
         '{project}', tags [\"evaluation-report\"], id {report_id}, your own summary as the text), then end the turn. \
         You can be held {left} more time(s) for it in this session."
    )
}

/// The id of the note that carries the attestation of the report queued as
/// `capture_id`.
pub fn attestation_id(capture_id: &str) -> String {
    format!("eval-attest-{capture_id}")
}

/// The hold that hands the session the call that sends its proof: the exact
/// `remember` arguments, the attestation as the text.
pub(crate) fn proof_text(att: &CopyAttestation) -> String {
    format!(
        "[THOR] Your weekly-check report '{report}' is filed and queued. One more call sends the main machine the proof of it \
         (a copy-attestation, taken from this session's own transcript). Tell the owner in one plain sentence that you are sending \
         the proof of the weekly check; nothing is needed from them. Then call mcp__thor__remember with exactly these arguments and \
         end the turn. Copy the text character for character: do not change, wrap, shorten or explain it, because the main machine \
         refuses a proof that was edited.\n\
         id: \"{id}\"\nkind: \"report\"\nproject: \"{project}\"\ntags: [\"{tag}\"]\ntext: {text}\n\
         The connector queues it like any other write; the main machine reads it to file your report and does not keep it as a note. \
         You are not held for it again. The report counts once the main machine has applied the queue, within the hour.",
        report = att.report,
        id = attestation_id(&att.capture_id),
        project = att.project,
        tag = ATTESTATION_TAG,
        text = att.to_text()
    )
}

/// THE COPY'S WEEKLY CHECK AT A STOP (see the module doc). `folder_project` is
/// the project the Stop was counted in; `transcripts` the root of Claude Code's
/// transcripts; `may_ask` is false at a Stop that may not start a new ask (a
/// second pass of a held turn, or a transcript THOR cannot read). Nothing here
/// writes the store, and nothing is held for a session that shows no sign of
/// the connector's tools (`session_has_connector`, `connector_configured`).
pub fn copy_stop(db: &Path, session: &str, folder_project: Option<&str>, transcripts: Option<&Path>, now: i64, may_ask: bool) -> CopyStop {
    let Some(root) = transcripts else { return CopyStop::Quiet };
    let _hold = crate::store_dir::hold_copy(db);
    let state = read_state(db);
    // The ask this session already holds: hand it the call that sends the
    // proof when its report is filed, hold again while it is not (a bounded
    // number of times).
    let open = state.asks.iter().find(|(_, a)| a.session == session && a.sent_unix.is_none() && !a.gave_up).map(|(p, _)| p.clone());
    if let Some(project) = open {
        let files = attest::session_transcripts(root, session);
        match find_filing(&files, session, Some(&project)) {
            Filing::Found(att) => {
                let sent = update_state(db, |state| {
                    if let Some(ask) = state.asks.get_mut(&project) {
                        ask.sent_unix = Some(now);
                        ask.report = Some(att.report.clone());
                    }
                });
                return match sent {
                    Ok(()) => CopyStop::Ask(proof_text(&att)),
                    Err(e) => unrecorded(&project, &e),
                };
            }
            Filing::Pending => return CopyStop::Quiet,
            Filing::None => {
                // `Some(Some(holds left))` while it may still hold, `Some(None)` once it gives up.
                let step = update_state(db, |state| {
                    let ask = state.asks.get_mut(&project)?;
                    if ask.holds < MAX_REHOLDS {
                        ask.holds += 1;
                        return Some(Some(MAX_REHOLDS - ask.holds));
                    }
                    ask.gave_up = true;
                    Some(None)
                });
                return match step {
                    Ok(None) => CopyStop::Quiet,
                    Ok(Some(Some(left))) => CopyStop::Ask(rehold_text(&project, &report_id_now(db, &project, now), left)),
                    Ok(Some(None)) => CopyStop::Say(format!(
                        "[THOR] The weekly-check report of '{project}' was not filed in this session, so nothing is held for it any \
                         more here. It is asked again in a later session."
                    )),
                    Err(e) => unrecorded(&project, &e),
                };
            }
        }
    }
    if !may_ask {
        return CopyStop::Quiet;
    }
    let Ok(store) = crate::store_dir::open_existing(db) else { return CopyStop::Quiet };
    let timeline = attest::session_timeline(root, session);
    let candidates = crate::usefulness::projects_of_session(
        &crate::usefulness::read_eval_debt_state(db),
        session,
        folder_project,
        &attest::projects_in(&timeline),
    );
    let suppress_secs = suppress_after_send_secs(crate::usefulness::cadence_in(db));
    for project in candidates {
        let recently = |a: &Ask| {
            a.sent_unix.is_some_and(|t| now - t < suppress_secs)
                || (a.sent_unix.is_none() && a.session != session && now - a.asked_unix < OTHER_SESSION_ASK_SECS)
        };
        if state.asks.get(&project).is_some_and(recently) {
            continue;
        }
        let facts = crate::usefulness::update_eval_debt_state(&store, db, Some(&project), now);
        let stop_here = folder_project == Some(project.as_str());
        let decision = crate::usefulness::stop_decision(&store, &facts, &project, session, &crate::usefulness::StopFacts { timeline: &timeline, stop_here, first_stop_is_free: true, now_unix: now, cadence: crate::usefulness::cadence_in(db) });
        if !matches!(decision, crate::usefulness::StopDecision::Ask(_)) {
            continue;
        }
        // Due. It is asked only where the report can be filed: a session with
        // no sign of THOR's connector tools is left alone, and says nothing.
        if !connector_configured(db) && !session_has_connector(&attest::session_transcripts(root, session)) {
            return CopyStop::Quiet;
        }
        let ask = Ask { session: session.to_string(), asked_unix: now, holds: 0, sent_unix: None, report: None, gave_up: false };
        return match update_state(db, |state| state.asks.insert(project.clone(), ask)) {
            Ok(_) => CopyStop::Ask(ask_text(&project, &report_id_now(db, &project, now))),
            Err(e) => unrecorded(&project, &e),
        };
    }
    CopyStop::Quiet
}
