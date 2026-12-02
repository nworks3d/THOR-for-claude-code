//! Units of the Stop-time validator of an evaluation report (the
//! watertight teeth build): what makes a filing count, what makes it not
//! count, format drift, and the carry of THOR's own open points counted from
//! the validator's records.

#![cfg(test)]

use super::fixture::{report, valid_filing};
use super::*;
use crate::attest::fixture::{attested_filing, attested_filing_unverified, filing_without_the_start_note, main_transcript};
use model::item::{Binding, Check, Kind, Severity, TargetKind};
use std::time::Duration;

mod validity;
mod carry;
mod skew;
mod skipped_and_rot;

const S1: &str = "0de7dc52-1b97-4b66-948f-61e4438043b2";

const S2: &str = "373e8610-8130-490d-ac29-56aa98709fd1";

const S3: &str = "5e1f0c3a-0000-4000-8000-000000000003";

/// A store on disk (the machine pass needs a folder beside it) and the
/// transcripts folder the validator reads.
struct Fx {
    dir: tempfile::TempDir,
    db: PathBuf,
    store: EventStore,
}

impl Fx {
    fn new() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("thor.db");
        let store = EventStore::new(&db).unwrap();
        Fx { dir, db, store }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("transcripts")
    }

    /// Every validator record written now, as a Stop writes them.
    fn stop(&mut self) -> Vec<EvaluationValidation> {
        let root = self.root();
        crate::attest::record_write_verifications_in(&mut self.store, S1, Some(&root));
        validate_new_reports(&mut self.store, Some(&root), S1)
    }

    /// A raw write, the way an older store or a program past the gate
    /// leaves one.
    fn raw(&mut self, session: &str, kind: EventKind, item: &Item, parent: Option<&str>) -> Event {
        let body = model::store::canonical_body(item).unwrap();
        self.store.append_event(session, session, "cli", kind, &item.id, parent, &body).unwrap()
    }

    /// One evaluation start of `project` by `session`, both writes (THOR's
    /// real machine pass, with a box nothing here runs out of).
    fn start(&mut self, session: &str, project: &str) -> EvaluationStart {
        let began = crate::eval_session::begin(&self.db, &mut self.store, session, project, "command").unwrap();
        crate::eval_session::decide(&mut self.store, began.start, Duration::from_secs(120))
    }
}

fn rule(id: &str, text: &str, bindings: Vec<Binding>, check: Option<Check>, project: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings,
        severity: Some(Severity::Irreversible),
        project: Some(project.to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("It turns out to be harmless.".to_string()),
        check,
    }
}

/// A file-check rule of `project`, written raw (an old rule): with no working
/// copy of the project registered, THOR's machine pass holds it by its own
/// open point `open-no-working-copy-<project>`.
fn unregistered_file_rule(fx: &mut Fx, id: &str, project: &str) {
    let item = rule(
        id,
        "README.md keeps `alpha line`.",
        vec![Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() }],
        Some(Check::Contains { path: "README.md".to_string(), literal: "alpha line".to_string() }),
        project,
    );
    let body = model::store::canonical_body(&item).unwrap();
    fx.store.append_event("legacy", id, "migration", EventKind::FactCreated, id, None, &body).unwrap();
}

/// A report stored past the tool server's filing gate, as if a program
/// wrote it: raw, but otherwise exactly what an attested `remember` leaves -
/// the stamp of the call, and the call's three lines in `session`'s
/// transcript - with `stored_text` as the text on the log.
fn filed_past_the_gate(fx: &mut Fx, session: &str, sent: &Item, stored_text: &str, tool_use_id: &str) -> Event {
    let root = fx.root();
    let args = crate::attest::fixture::filing_args(sent);
    let mut transcript = main_transcript(&root, session);
    transcript.call(tool_use_id, "mcp__thor__remember", &args).write();
    let att = crate::attest::att_for_call(&crate::attest::fixture::meta(tool_use_id), Some(session), &args, "remember", Some(&root));
    let mut stored = sent.clone();
    stored.text = stored_text.to_string();
    let body = model::store::with_att(model::store::canonical_body(&stored).unwrap(), Some(&att)).unwrap();
    let event = fx.store.append_event(session, session, "mcp", EventKind::FactCreated, &sent.id, None, &body).unwrap();
    let marker = crate::attest::write_marker("mcp__thor__remember", Some(tool_use_id), Some(&args)).unwrap();
    transcript
        .hook_context(tool_use_id, "mcp__thor__remember", &marker)
        .result(tool_use_id, &format!("stored '{}' (Report, event seq {})", sent.id, event.seq))
        .write();
    event
}

/// The machine block THOR writes for `start` filed at the log's tip now.
fn machine_block_now(fx: &Fx, start: &EvaluationStart) -> (String, i64) {
    let filed = fx.store.get_next_seq().unwrap() - 1;
    let block = format!(
        "{}\n\n{}\n",
        model::store::render_machine_section(&fx.store, start, filed),
        model::gate::AGENT_SECTION_BEGIN
    );
    (block, filed)
}

fn invalid_why(validation: Validation) -> String {
    match validation {
        Validation::Invalid(why) => why,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

// ------------------------------------------------------------- (1) attestation

impl Fx {
    fn filed_past(&mut self, sent: &Item, stored_text: &str) -> Event {
        filed_past_the_gate(self, S1, sent, stored_text, "toolu_past")
    }
}

// ------------------------------------------------------------- (2) the start note
