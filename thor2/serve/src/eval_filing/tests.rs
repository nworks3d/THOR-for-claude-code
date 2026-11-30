//! Units of the Stop-time validator of an evaluation report (step 16 of the
//! watertight teeth build): what makes a filing count, what makes it not
//! count, format drift, and the carry of THOR's own open points counted from
//! the validator's records.

#![cfg(test)]

use super::fixture::{report, valid_filing};
use super::*;
use crate::attest::fixture::{attested_filing, attested_filing_unverified, filing_without_the_start_note, main_transcript};
use model::item::{Binding, Check, Kind, Severity, TargetKind};
use std::time::Duration;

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

/// FIELD DEFECT 3 (2026-10-01): a report filed through the THOR tool itself,
/// before the build that checks filings was installed, was described as
/// "written by another program (the command line, a repair tool or an older
/// build)". The rule stands - it does not count - but the words say what
/// happened: filed before THOR 2.5 checked filings. A report written past the
/// tools AFTER checked filings began keeps the other wording.
#[test]
fn a_report_filed_before_checks_began_says_so_plainly() {
    let mut fx = Fx::new();
    crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let early = report("eval-fxp-2026-09-30", "fxp", "TLDR: filed through the tool, before filings were checked.");
    fx.raw(S1, EventKind::FactCreated, &early, None);
    // Checked filings begin: the first write THOR's attester verifies.
    let checked = rule("checked-rule", "Run the demo linter before `demo-release`.", vec![Binding::Target { kind: TargetKind::Command, value: "demo-release".to_string() }], None, "fxp");
    fx.raw(S2, EventKind::FactCreated, &checked, None);
    crate::attest::fixture::attest_every_write(&mut fx.store, S2);
    let why = invalid_why(validate(&fx.store, &early.id, Some(&fx.root())));
    assert!(why.contains("filed before THOR 2.5 checked filings; does not count after the upgrade"), "{why}");
    assert!(!why.contains("written by another program"), "{why}");

    let late = report("eval-fxp-2026-10-01", "fxp", "TLDR: written past the tools after checks began.");
    fx.raw(S1, EventKind::FactCreated, &late, None);
    let why = invalid_why(validate(&fx.store, &late.id, Some(&fx.root())));
    assert!(why.contains("written by another program") && !why.contains("filed before THOR 2.5"), "{why}");

    // A record written by the build before this one keeps its words on the
    // log; every reader shows today's.
    let mut old_record = EvaluationValidation {
        valid: false,
        why: format!("{NOT_ATTESTED} (it carries no stamp of THOR's tool server - it was written by another program (the command line, a repair tool or an older build))"),
        drift: false,
        report: early.id.clone(),
        report_seq: 1,
        project: Some("fxp".to_string()),
        session: S1.to_string(),
        agent: None,
        started_seq: None,
        filed_seq: None,
        filed_at: None,
        machine_sha256: None,
        verdicts: VerdictShares::default(),
        carry: Vec::new(),
    };
    assert!(why_in_words(&fx.store, &old_record).contains("filed before THOR 2.5 checked filings"));
    old_record.report_seq = i64::MAX;
    assert!(why_in_words(&fx.store, &old_record).contains("written by another program"), "after checks began: unchanged");
}

/// R16.1 / R16.3 at the unit level: a report that reached the log without a
/// THOR tool call of its session - an older binary, the model CLI, a repair
/// tool - never counts, and the record says why.
#[test]
fn report_without_attestation_is_invalid() {
    let mut fx = Fx::new();
    crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let old = report("eval-fxp-2026-09-28", "fxp", "TLDR: filed by an older binary.");
    fx.raw(S1, EventKind::FactCreated, &old, None);
    let why = invalid_why(validate(&fx.store, &old.id, Some(&fx.root())));
    assert!(why.starts_with(NOT_ATTESTED) && why.contains("no stamp of THOR's tool server"), "{why}");

    let written = fx.stop();
    assert_eq!(written.len(), 1, "recorded once");
    assert!(!written[0].valid && !written[0].drift && written[0].why == why, "{:?}", written[0]);
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")), None, "a report on file that does not count silences nothing");
    assert_eq!(newest_invalid_report(&fx.store, Some("fxp")), Some((old.id.clone(), why)));
}

/// Field test 14, C2 and C3: two dead reports sit after the last one that
/// counts. The ask names the counting one and every dead one with its reason,
/// and a new evaluation's window starts at the counting report, not at the
/// newest dead one - else the refusals and skew events inside a dead report's
/// window never reach a report that counts.
#[test]
fn dead_reports_neither_hide_the_counting_one_nor_restart_the_window() {
    let mut fx = Fx::new();
    let root = fx.root();
    crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let good = report("eval-fxp-2026-09-28", "fxp", "TLDR: this one counts.");
    let good_event = attested_filing(&mut fx.store, &root, S1, &good, "toolu_f1").unwrap();
    assert_eq!(fx.stop().len(), 1);
    let dead_a = report("eval-fxp-2026-09-29", "fxp", "TLDR: written past the tools.");
    let dead_b = report("eval-fxp-2026-09-30", "fxp", "TLDR: written past the tools too.");
    fx.raw(S1, EventKind::FactCreated, &dead_a, None);
    fx.raw(S1, EventKind::FactCreated, &dead_b, None);
    assert_eq!(fx.stop().len(), 2);

    let (counting, dead) = reports_not_counted(&fx.store, "fxp");
    assert_eq!(counting.as_deref(), Some(good.id.as_str()));
    let ids: Vec<&str> = dead.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, [dead_b.id.as_str(), dead_a.id.as_str()], "newest first, every dead one");
    assert!(dead.iter().all(|(_, why)| !why.is_empty()), "{dead:?}");

    assert!(model::store::newest_evaluation_report_seq(&fx.store, Some("fxp")) > good_event.seq, "fixture sanity: a dead report is newer");
    let frozen = model::store::frozen_now(&fx.store, S2, "fxp", "command", 0).unwrap();
    assert_eq!(frozen.prev_report_seq, good_event.seq, "the window starts at the report that counts");
    assert_eq!(model::store::newest_counting_evaluation_seq(&fx.store, Some("fxp")), good_event.seq);
    assert_eq!(model::store::newest_counting_evaluation_seq(&fx.store, Some("other")), 0);
}

/// 2026-10-12: the first evaluation of a project listed a hook launch failure
/// of 2026-10-06 that another project's counting evaluation had already
/// listed. THOR's health belongs to the machine: what an evaluation of ANY
/// project that counted already covered is not listed again, and a failure
/// after it still is.
#[test]
fn a_new_project_does_not_inherit_the_hook_failures_another_projects_evaluation_listed() {
    let mut fx = Fx::new();
    let root = fx.root();
    // A fixture event written raw: a test holds no THOR actor token.
    let record_fault = |store: &mut thor_core::event_store::EventStore, id: &str| {
        let fault = model::store::HookFault {
            tool_use_id: id.to_string(),
            hook_event: "SessionStart".to_string(),
            exit_code: 126,
            at: "2026-10-06T22:29:00Z".to_string(),
            host_wide: false,
            quick_silent: false,
        };
        let body = serde_json::json!({ "hook_fault": fault }).to_string();
        let entity = model::store::hook_fault_entity(S1);
        store
            .append_event(S1, S1, model::store::ATTESTER_ACTOR, EventKind::GateStoodAside, &entity, None, &body)
            .unwrap();
    };
    record_fault(&mut fx.store, "toolu_old");
    crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let good = report("eval-fxp-2026-10-12", "fxp", "TLDR: this one counts.");
    attested_filing(&mut fx.store, &root, S1, &good, "toolu_f1").unwrap();
    assert_eq!(fx.stop().len(), 1);

    // The first evaluation of ANOTHER project (no report of its own: 0).
    let tip = fx.store.get_next_seq().unwrap() - 1;
    let signals = model::store::signals_so_far(&fx.store, 0, tip, &std::collections::HashSet::new());
    assert_eq!(signals.hook_failures, 0, "already listed by fxp's evaluation: {}", signals.health);

    // A failure after that evaluation is new, and is listed.
    record_fault(&mut fx.store, "toolu_new");
    let tip = fx.store.get_next_seq().unwrap() - 1;
    let signals = model::store::signals_so_far(&fx.store, 0, tip, &std::collections::HashSet::new());
    assert_eq!(signals.hook_failures, 1, "{}", signals.health);
}

// ------------------------------------------------------------- (4) the machine block

/// B1 at the reader: a machine block that is not the one THOR derives from
/// the log for its N and F - written past the gate - never counts.
#[test]
fn machine_block_differing_from_the_log_is_invalid() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    let forged = block.replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: 0 item(s), all judged with care", 1);
    assert_ne!(forged, block, "fixture sanity: the block was changed");
    let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
    fx.filed_past(&sent, &format!("{forged}{}", sent.text));
    let why = invalid_why(validate(&fx.store, &sent.id, Some(&fx.root())));
    assert!(why.contains("machine section is not the one THOR derives from the log"), "{why}");

    // The same filing with the block THOR derives passes this check.
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    fx.filed_past(&sent, &format!("{block}{}", sent.text));
    assert!(matches!(validate(&fx.store, &sent.id, Some(&fx.root())), Validation::Valid(_)));
}

/// 2026-10-06: a report filed by a tool server older than the hook's checker
/// did not count, and the reason blamed the agent ("edited, or written past
/// the filing gate"). A block whose header names another renderer revision -
/// or none, as before the header carried one - is version skew: the reason
/// says so, tells what to do, and the validator's record is what the next
/// machine section counts.
#[test]
fn a_block_from_another_renderer_revision_is_named_version_skew_not_an_edit() {
    for header in [
        "; renderer 1".to_string(),                           // an older revision
        String::new(),                                        // written before the header carried one
        format!("; renderer {}", model::gate::MACHINE_RENDERER_REV + 1), // a newer tool server than the checker
    ] {
        let mut fx = Fx::new();
        let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
        main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
        let (block, _) = machine_block_now(&fx, &start);
        let current = format!("; renderer {}", model::gate::MACHINE_RENDERER_REV);
        let skewed = block.replacen(&current, &header, 1).replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: no items", 1);
        assert_ne!(skewed, block, "fixture sanity");
        let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
        fx.filed_past(&sent, &format!("{skewed}{}", sent.text));
        let why = invalid_why(validate(&fx.store, &sent.id, Some(&fx.root())));
        assert!(why.starts_with(model::store::SKEW_WHY), "{header:?}: {why}");
        assert!(why.contains("restart Claude") && why.contains("nothing was edited"), "{why}");
        assert!(!why.contains("edited, or written past"), "{why}");
    }
}

/// The same revision with other bytes IS an edit (or a write past the gate),
/// and the reason points at the first line that differs.
#[test]
fn a_block_of_the_same_revision_with_other_bytes_names_the_first_differing_line() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    let forged = block.replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: 0 item(s), all judged with care", 1);
    let line = block.lines().zip(forged.lines()).position(|(a, b)| a != b).expect("a differing line") + 1;
    let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
    fx.filed_past(&sent, &format!("{forged}{}", sent.text));
    let why = invalid_why(validate(&fx.store, &sent.id, Some(&fx.root())));
    assert!(why.contains("edited, or written past the filing gate"), "{why}");
    assert!(why.contains(&format!("first differs at line {line} ")), "{why}");
    assert!(!why.starts_with(model::store::SKEW_WHY), "{why}");
}

impl Fx {
    fn filed_past(&mut self, sent: &Item, stored_text: &str) -> Event {
        filed_past_the_gate(self, S1, sent, stored_text, "toolu_past")
    }
}

// ------------------------------------------------------------- (2) the start note

/// A filing whose session was never shown the start note - no Stop ask,
/// typed command or skill call of it carries the lists - does not count.
#[test]
fn start_note_missing_from_the_transcript_is_invalid() {
    let mut fx = Fx::new();
    let root = fx.root();
    filing_without_the_start_note(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    let why = invalid_why(validate(&fx.store, "eval-fxp-a", Some(&root)));
    assert!(why.contains("the start note of 'evaluation-start-fxp-") && why.contains("is not in session"), "{why}");

    // Shown as the Stop ask's block reason, it counts.
    let start = model::store::evaluation_starts_of_session(&fx.store, S1).pop().unwrap();
    let mut fx2 = Fx::new();
    let root2 = fx2.root();
    let start2 = crate::attest::fixture::quiet_start(&mut fx2.store, S1, "fxp");
    main_transcript(&root2, S1).stop_block(&format!("[THOR] asked.\n\n{}", crate::eval_session::start_note(&start2))).write();
    filing_without_the_start_note(&mut fx2.store, &root2, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    assert!(matches!(validate(&fx2.store, "eval-fxp-a", Some(&root2)), Validation::Valid(_)), "{start:?}");
}

// ------------------------------------------------------------- recorded once

/// G16.1 at the unit level: a valid filing is recorded ONCE, read back by
/// every later reader, and keeps counting after a typo fix below its machine
/// block - but not after its block is changed.
#[test]
fn valid_report_is_recorded_once_and_read_back() {
    let mut fx = Fx::new();
    let root = fx.root();
    let filed = report("eval-fxp-2026-09-28", "fxp", "TLDR: evaluaton of fxp.");
    let event = attested_filing(&mut fx.store, &root, S1, &filed, "toolu_f1").unwrap();
    let written = fx.stop();
    assert_eq!(written.len(), 1);
    let record = &written[0];
    assert!(record.valid && record.why.is_empty() && !record.drift, "{record:?}");
    assert_eq!((record.report.as_str(), record.report_seq, record.session.as_str()), ("eval-fxp-2026-09-28", event.seq, S1));
    assert_eq!(record.agent, None);
    let stored = model::store::show(&fx.store, &filed.id).unwrap();
    let block = model::gate::machine_block(&stored.text).unwrap();
    assert_eq!(record.machine_sha256.as_deref(), Some(model::store::machine_block_digest(block).as_str()));
    let (n, f) = model::gate::machine_section_range(&stored.text).unwrap();
    assert_eq!((record.started_seq, record.filed_seq), (Some(n), Some(f)));
    assert!(record.filed_at.as_deref().and_then(unix_of_timestamp).is_some(), "{record:?}");
    let validator_events: Vec<Event> = fx
        .store
        .get_events_by_entity(&filed.id)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == model::store::EVAL_VALIDATOR_ACTOR)
        .collect();
    assert_eq!(validator_events.len(), 1);
    assert_eq!(validator_events[0].session_id, S1);

    assert!(fx.stop().is_empty(), "a later Stop reads the record and writes nothing");
    assert_eq!(current_validation(&fx.store, &filed.id).as_ref(), Some(record));
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")).as_ref(), Some(record));
    assert_eq!(newest_invalid_report(&fx.store, Some("fxp")), None);

    // A typo fix below the machine block: still this project's evaluation.
    let mut fixed = stored.clone();
    fixed.text = stored.text.replace("evaluaton", "evaluation");
    let head = fx.store.get_events_by_entity(&filed.id).unwrap().into_iter().rfind(|e| e.kind == EventKind::FactCreated).unwrap();
    let typo = fx.raw(S1, EventKind::FactRevised, &fixed, Some(&head.this_hash));
    assert!(fx.stop().is_empty(), "a revise that files nothing new is not a new filing");
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")).as_ref(), Some(record), "the block's digest is unchanged");

    // A changed block: it no longer counts.
    let mut edited = fixed.clone();
    edited.text = fixed.text.replacen("JUDGEMENT:", "JUDGEMENT (all read):", 1);
    fx.raw(S1, EventKind::FactRevised, &edited, Some(&typo.this_hash));
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")), None, "the machine block no longer hashes to the record");
}

// ------------------------------------------------------------- D14

/// R16.7: the session's transcript deleted after an attested filing - the
/// report is recorded as invalid, never as drift.
#[test]
fn a_missing_transcript_is_invalid_never_drift() {
    let mut fx = Fx::new();
    let root = fx.root();
    attested_filing_unverified(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    let written = fx.stop();
    assert_eq!(written.len(), 1);
    assert!(!written[0].valid && !written[0].drift, "{:?}", written[0]);
    assert!(written[0].why.contains("the session's transcript is gone"), "{}", written[0].why);
    assert!(!drift_recorded(&fx.store));
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")), None);
}

/// R16.9: a transcript of more than 64 KB whose lines use a shape THOR does
/// not know - no report counts, the record says drift, and the Stop's own
/// question for the session says so too.
#[test]
fn an_unreadable_transcript_shape_is_drift_and_nothing_counts() {
    let mut fx = Fx::new();
    let root = fx.root();
    attested_filing_unverified(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    let file = root.join(crate::attest::fixture::PROJECT_FOLDER).join(format!("{S1}.jsonl"));
    let unknown = r#"{"kind":"turn","parts":[{"call":{"ref":"x1","tool":"remember","args":{"id":"eval-fxp-a"}}}],"pad":"PAD"}"#
        .replace("PAD", &"z".repeat(900));
    let lines: Vec<String> = std::iter::repeat_n(unknown, 110).collect();
    std::fs::write(&file, lines.join("\n") + "\n").unwrap();
    assert!(std::fs::metadata(&file).unwrap().len() > DRIFT_MIN_BYTES);
    assert!(session_drifted(&fx.db, Some(&root), S1));
    assert!(matches!(validate(&fx.store, "eval-fxp-a", Some(&root)), Validation::Drift(_)));

    let written = fx.stop();
    assert_eq!(written.len(), 1);
    assert!(written[0].drift && !written[0].valid, "{:?}", written[0]);
    assert!(drift_recorded(&fx.store));
    assert_eq!(newest_valid_evaluation(&fx.store, Some("fxp")), None, "nothing counts during drift");

    // A small transcript of the same shape is no drift: just no call.
    let mut fx = Fx::new();
    let root = fx.root();
    attested_filing_unverified(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    let file = root.join(crate::attest::fixture::PROJECT_FOLDER).join(format!("{S1}.jsonl"));
    std::fs::write(&file, "{\"kind\":\"turn\"}\n").unwrap();
    assert!(!session_drifted(&fx.db, Some(&root), S1));
    assert!(matches!(validate(&fx.store, "eval-fxp-a", Some(&root)), Validation::Invalid(_)));
}

/// C3b probe B0: a chat-only first turn (no tool call at all) whose transcript
/// is over 64 KB only because of the injected context is readable, not drift -
/// even when that context mentions the word tool_use in plain text.
#[test]
fn a_large_transcript_with_no_tool_call_is_no_drift() {
    let fx = Fx::new();
    let root = fx.root();
    std::fs::create_dir_all(root.join(crate::attest::fixture::PROJECT_FOLDER)).unwrap();
    let file = root.join(crate::attest::fixture::PROJECT_FOLDER).join(format!("{S1}.jsonl"));
    let context = r#"{"type":"attachment","attachment":{"type":"hook_additional_context","content":["PAD a tool_use block is what Claude Code writes for a call"]}}"#
        .replace("PAD", &"z".repeat(900));
    let chat = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Hello."}]}}"#.to_string();
    let mut lines: Vec<String> = std::iter::repeat_n(context, 110).collect();
    lines.push(chat);
    std::fs::write(&file, lines.join("
") + "
").unwrap();
    assert!(std::fs::metadata(&file).unwrap().len() > DRIFT_MIN_BYTES);
    assert!(!session_drifted(&fx.db, Some(&root), S1), "no tool call to read is not a shape THOR cannot read");
}

/// A transcript that does hold tool calls but only in a shape THOR does not
/// know (a tool_use block without its id) is drift; one known call among
/// them is not.
#[test]
fn tool_calls_that_cannot_be_read_are_drift_and_one_readable_call_is_not() {
    let fx = Fx::new();
    let root = fx.root();
    std::fs::create_dir_all(root.join(crate::attest::fixture::PROJECT_FOLDER)).unwrap();
    let file = root.join(crate::attest::fixture::PROJECT_FOLDER).join(format!("{S1}.jsonl"));
    let broken = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","call":"c1","pad":"PAD"}]}}"#
        .replace("PAD", &"z".repeat(900));
    let mut lines: Vec<String> = std::iter::repeat_n(broken, 110).collect();
    std::fs::write(&file, lines.join("
") + "
").unwrap();
    assert!(session_drifted(&fx.db, Some(&root), S1));
    let known = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"toolu_1","name":"Read","input":{}}]}}"#;
    lines.push(known.to_string());
    std::fs::write(&file, lines.join("
") + "
").unwrap();
    assert!(!session_drifted(&fx.db, Some(&root), S1));
}

// ------------------------------------------------------------- D10

/// R16.8: an item on the frozen judgement list changed in the window by a
/// program (no THOR tool call), and a report stored past the tool server's
/// gate - the reader alone finds it: invalid, naming the item, the seq and
/// the door.
#[test]
fn a_side_door_write_to_a_frozen_item_makes_the_report_invalid() {
    let mut fx = Fx::new();
    let listed = Item {
        id: "fx-listed".to_string(),
        kind: Kind::Rule,
        text: "Run the spelling pass over docs before a release.".to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Command, value: "fx-spell".to_string() }],
        severity: None,
        project: Some("fxp".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("Skipping the spelling pass never cost anything.".to_string()),
        check: None,
    };
    model::store::declare(&mut fx.store, "t", "t", "t", &listed).unwrap();
    for i in 0..model::store::JUDGEMENT_DEBT_AFTER {
        crate::deliver::record_delivery_with_trigger(&mut fx.store, &crate::deliver::nth_session(S1, i), S1, "hook", "2026-09-28T00:00:00Z", std::slice::from_ref(&listed.id), Some("fx-spell"));
    }
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    assert_eq!(start.frozen.judgement, vec!["fx-listed".to_string()], "fixture sanity: the item is on the frozen list");
    main_transcript(&fx.root(), S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let archived = model::store::archive(&mut fx.store, "cli", "cli", "cli", "fx-listed", "the spelling pass is gone", None).unwrap();
    let (block, _) = machine_block_now(&fx, &start);
    let sent = report("eval-fxp-a", "fxp", "TLDR.");
    fx.filed_past(&sent, &format!("{block}{}", sent.text));
    let why = invalid_why(validate(&fx.store, &sent.id, Some(&fx.root())));
    assert!(
        why.contains(&format!("'fx-listed' was changed at log seq {} outside an attested THOR call of this evaluation", archived.seq))
            && why.contains("written by 'cli' with no stamp"),
        "{why}"
    );
}

// ------------------------------------------------------------- carry (B5)

/// Three evaluations of a project with no registered working copy, filed by
/// S1, S2 and S3: the carry of the subject is counted from the validator's
/// records - 0 before the first, 1 before the second - per subject, and a
/// subject another point holds is counted apart.
#[test]
fn carry_is_counted_from_validator_events_per_subject() {
    let mut fx = Fx::new();
    let root = fx.root();
    unregistered_file_rule(&mut fx, "fx-file", "fxp");
    unregistered_file_rule(&mut fx, "beta-file", "beta");
    let first = fx.start(S1, "fxp");
    assert_eq!(first.frozen.machine.as_ref().unwrap().points.len(), 1, "{:?}", first.frozen.machine);
    let one = valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");
    assert_eq!(one.carry.iter().map(|c| (c.subject.as_str(), c.carried, c.session.as_str())).collect::<Vec<_>>(), vec![("fxp", 0, S1)]);
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "fxp", i64::MAX), 1);
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "beta", i64::MAX), 0, "per subject");
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "beta", "fxp", i64::MAX), 0, "per project");

    fx.start(S2, "fxp");
    let two = valid_filing(&mut fx.store, &root, S2, &report("eval-fxp-2", "fxp", "TLDR two."), "toolu_f2");
    assert_eq!(two.carry.iter().map(|c| (c.subject.as_str(), c.carried, c.session.as_str())).collect::<Vec<_>>(), vec![("fxp", 1, S2)]);
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "fxp", i64::MAX), 2);

    // An invalid filing carries nothing.
    let third = fx.start(S3, "fxp");
    filing_without_the_start_note(&mut fx.store, &root, S3, &report("eval-fxp-3", "fxp", "TLDR three."), "toolu_f3").unwrap();
    crate::attest::record_write_verifications_in(&mut fx.store, S3, Some(&root));
    validate_new_reports(&mut fx.store, Some(&root), S3);
    assert!(!current_validation(&fx.store, "eval-fxp-3").unwrap().valid);
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "fxp", i64::MAX), 2, "{third:?}");
}

/// R16.4 (spec intent): THOR's own point closed and written again for the
/// same subject - the next start re-creates it - keeps its carry, because
/// the carry is counted per subject from the validator's records. A retract
/// of the point from outside THOR is refused at the store's fence (the only
/// actor that may write it is `eval-machine`).
#[test]
fn retract_and_refile_does_not_reset_the_carry() {
    let mut fx = Fx::new();
    let root = fx.root();
    unregistered_file_rule(&mut fx, "fx-file", "fxp");
    fx.start(S1, "fxp");
    valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");

    let side_door = model::store::retract(&mut fx.store, "cli", "cli", "cli", "open-no-working-copy-fxp", "done", None);
    assert!(matches!(side_door, Err(model::store::WriteError::Refused(_))), "{side_door:?}");

    super::fixture::close_point(&mut fx.store, S1, "open-no-working-copy-fxp");
    assert!(model::store::open_points(&fx.store, Some("fxp")).is_empty(), "closed");
    let next = fx.start(S2, "fxp");
    let point = &next.frozen.machine.as_ref().unwrap().points[0];
    assert_eq!(point.id, "open-no-working-copy-fxp", "the next start re-creates the point for the same subject");
    assert_eq!(point.carried_by.len(), 1, "carried 1, not 0: {point:?}");
    assert_eq!(model::store::carried_by_valid_evaluations(&fx.store, "fxp", "fxp", i64::MAX), 1);
}

/// B5: the third start of a project whose subject two valid evaluations
/// carried puts the point in the OWNER QUEUE - its text and the start note
/// say the owner decides and name every carrying session with its date -
/// and the third filing is not refused for it.
#[test]
fn owner_queue_names_every_carrying_session() {
    let mut fx = Fx::new();
    let root = fx.root();
    unregistered_file_rule(&mut fx, "fx-file", "fxp");
    fx.start(S1, "fxp");
    let one = valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");
    fx.start(S2, "fxp");
    let two = valid_filing(&mut fx.store, &root, S2, &report("eval-fxp-2", "fxp", "TLDR two."), "toolu_f2");
    let third = fx.start(S3, "fxp");
    let date = |v: &EvaluationValidation| v.filed_at.clone().unwrap()[..10].to_string();
    let named = format!(
        "owner decides - carried by 2 valid evaluation(s), the last 2: session {} on {}, {} on {}",
        &S1[..8],
        date(&one),
        &S2[..8],
        date(&two)
    );
    let note = crate::eval_session::start_note(&third);
    assert!(note.contains(&named), "the start note: {note}");
    let point = model::store::open_points(&fx.store, Some("fxp")).pop().unwrap();
    assert!(point.text.contains("the owner decides - carried by session") && point.text.contains(S2), "{}", point.text);
    let queue = model::store::owner_queue(&fx.store, "fxp");
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].1.iter().map(|c| c.session.as_str()).collect::<Vec<_>>(), vec![S1, S2]);

    let filed = valid_filing(&mut fx.store, &root, S3, &report("eval-fxp-3", "fxp", "TLDR three."), "toolu_f3");
    let text = model::store::show(&fx.store, "eval-fxp-3").unwrap().text;
    assert!(text.contains(&format!("in the owner queue: the owner decides - the last 2: session {} on", &S1[..8])), "{text}");
    assert_eq!(filed.carry[0].carried, 2);
}

/// A filing that is a THOR call is validated at its OWN session's Stop only:
/// another session's Stop may run before the call's lines are all on disk.
/// A report that is no THOR call at all is decided by any main-session Stop.
#[test]
fn another_sessions_stop_leaves_the_filing_to_its_own() {
    let mut fx = Fx::new();
    let root = fx.root();
    attested_filing_unverified(&mut fx.store, &root, S1, &report("eval-fxp-a", "fxp", "TLDR."), "toolu_f1").unwrap();
    assert!(validate_new_reports(&mut fx.store, Some(&root), S2).is_empty(), "not S2's to decide");
    let written = validate_new_reports(&mut fx.store, Some(&root), S1);
    assert_eq!(written.len(), 1);
    assert!(written[0].valid, "{:?}", written[0]);

    let old = report("eval-beta-old", "beta", "TLDR: filed by an older binary.");
    fx.raw("mcp", EventKind::FactCreated, &old, None);
    let written = validate_new_reports(&mut fx.store, Some(&root), S2);
    assert_eq!(written.iter().map(|r| r.report.as_str()).collect::<Vec<_>>(), vec!["eval-beta-old"]);
}

// ------------------------------------------------------------- step 21

/// An old rule with NO project whose check reads a file, written raw: no
/// working copy anywhere can try it, so THOR's machine pass holds it
/// (`Blocker::global_rules`).
fn global_file_rule(fx: &mut Fx, id: &str) {
    let item = Item {
        project: None,
        ..rule(
            id,
            "Every repo keeps `eol=lf` in .gitattributes.",
            vec![Binding::Target { kind: TargetKind::Command, value: "git add".to_string() }],
            Some(Check::Contains { path: ".gitattributes".to_string(), literal: "eol=lf".to_string() }),
            "unused",
        )
    };
    let body = model::store::canonical_body(&item).unwrap();
    fx.store.append_event("legacy", id, "migration", EventKind::FactCreated, id, None, &body).unwrap();
}

/// Decision 5 of step 21: rules with no project held for lack of a working
/// copy get ONE store-wide point - not one per evaluated project - that no
/// project's owner budget counts, and whose carry is counted once across
/// every project's valid evaluations. Every project's evaluation still holds
/// those rules as blocked, never on its batch.
#[test]
fn global_rules_hold_one_store_wide_point_counted_once() {
    let mut fx = Fx::new();
    let root = fx.root();
    global_file_rule(&mut fx, "glob-file");
    let point_id = "open-no-working-copy--global-rules";

    let first = fx.start(S1, "fxp");
    let machine = first.frozen.machine.clone().unwrap();
    assert_eq!((machine.blocked, first.frozen.batch().len()), (1, 0), "blocked, never the agent's batch: {machine:?}");
    assert_eq!(machine.points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec![point_id], "{machine:?}");
    valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");

    let second = fx.start(S2, "beta");
    let machine = second.frozen.machine.clone().unwrap();
    assert_eq!((machine.blocked, second.frozen.batch().len()), (1, 0), "{machine:?}");
    assert_eq!(machine.points.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec![point_id], "the same one point: {machine:?}");
    valid_filing(&mut fx.store, &root, S2, &report("eval-beta-1", "beta", "TLDR two."), "toolu_f2");

    let store_wide: Vec<_> = model::store::open_points(&fx.store, None).into_iter().filter(|p| p.machine).collect();
    assert_eq!(store_wide.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec![point_id], "one point in the whole store");
    for project in ["fxp", "beta"] {
        assert!(model::store::open_points(&fx.store, Some(project)).is_empty(), "no point of {project}'s own");
        assert!(model::store::owner_queue(&fx.store, project).is_empty(), "{project}'s budget of 8 does not count it");
    }
    let carriers = model::store::carriers_of(&fx.store, "fxp", model::store::GLOBAL_RULES_SUBJECT, i64::MAX);
    assert_eq!(carriers.iter().map(|c| c.session.as_str()).collect::<Vec<_>>(), vec![S1, S2], "carried by both projects' evaluations");
    assert_eq!(model::store::GLOBAL_RULES_POINT_ID, point_id, "the id stays stable");
    let queue = model::store::store_wide_owner_queue(&fx.store);
    assert_eq!(queue.iter().map(|(p, c)| (p.id.as_str(), c.len())).collect::<Vec<_>>(), vec![(point_id, 2)], "counted once in the owner queue");

    let third = fx.start(S3, "fxp");
    assert!(third.frozen.batch().is_empty());
    let point = model::store::open_points(&fx.store, None).into_iter().find(|p| p.id == point_id).unwrap();
    assert!(point.text.starts_with("IN THE OWNER QUEUE") && point.text.contains(S2), "{}", point.text);
}

/// The owner-queue opening of THOR's point reads as one sentence: no run of
/// spaces left by a lost line break.
#[test]
fn the_owner_queue_point_text_has_no_lost_line_break() {
    let mut fx = Fx::new();
    let root = fx.root();
    unregistered_file_rule(&mut fx, "fx-file", "fxp");
    fx.start(S1, "fxp");
    valid_filing(&mut fx.store, &root, S1, &report("eval-fxp-1", "fxp", "TLDR one."), "toolu_f1");
    fx.start(S2, "fxp");
    let point = model::store::open_points(&fx.store, Some("fxp")).pop().unwrap();
    assert!(point.text.contains("valid evaluation(s) were filed while this still held, and no agent can lift it."), "{}", point.text);
    assert!(!point.text.contains("  "), "{}", point.text);
}

// ------------------------------------------------------- version skew, before and after

/// FIELD TEST 13, D1: a tool server that would write a dead report is refused
/// BEFORE it writes, with the plain fix, by comparing the renderer revision it
/// renders with against the one the installed checker prints.
#[test]
fn a_filing_the_installed_checker_could_not_count_is_refused_before_it_is_written() {
    let own = model::gate::MACHINE_RENDERER_REV;
    let same = serve_version(own);
    assert_eq!(checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, Some(&same)), None, "the same format: nothing to say");
    let newer = checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, Some(&serve_version(own + 1))).expect("a newer checker");
    assert!(newer.starts_with("REFUSED: this tool server renders the evaluation machine section in format"), "{newer}");
    assert!(newer.contains(&format!("format {own}")) && newer.contains(&format!("reads format {}", own + 1)), "{newer}");
    assert!(newer.contains("Nothing was written") && newer.contains("restart Claude"), "{newer}");
    assert!(newer.contains("end your turn") && newer.contains("DONE WHEN"), "{newer}");
    assert!(checker_skew_refusal(own + 1, model::gate::FILING_FORMAT_REV, Some(&serve_version(own))).is_some(), "a tool server newer than the checker is skew too");
    // Never a new way to block: a checker that cannot be run, or prints no revision, refuses nothing.
    assert_eq!(checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, None), None);
    assert_eq!(checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, Some("serve 2.5.0 (build 0123456789ab)\n")), None);
    assert_eq!(checker_skew_refusal(own, model::gate::FILING_FORMAT_REV, Some("")), None);
    let nowhere = tempfile::tempdir().unwrap();
    assert_eq!(installed_checker_version(nowhere.path()), None, "no serve program beside it");
}

fn serve_version(revision: u32) -> String {
    format!("serve 2.5.0 (build 0123456789ab, renderer {revision})\n")
}

/// A session whose filing was refused as version skew is told, in one line and
/// without a hold, to restart; once its transcript shows it started again it is
/// asked normally (D2).
#[test]
fn after_a_skew_the_session_is_told_to_restart_until_it_has_started_again() {
    let mut fx = Fx::new();
    let root = fx.root();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&root, S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    let current = format!("; renderer {}", model::gate::MACHINE_RENDERER_REV);
    let skewed = block.replacen(&current, "; renderer 1", 1).replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: no items", 1);
    let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
    fx.filed_past(&sent, &format!("{skewed}{}", sent.text));
    let written = fx.stop();
    assert_eq!(written.len(), 1);
    assert!(written[0].why.starts_with(model::store::SKEW_WHY), "{}", written[0].why);

    assert_eq!(skew_awaiting_restart(&fx.store, "fxp", S1, None), None, "no transcripts folder: fail open");
    assert_eq!(skew_awaiting_restart(&fx.store, "fxp", S2, Some(&root)), None, "another session's skew is not this one's");
    assert_eq!(skew_awaiting_restart(&fx.store, "other", S1, Some(&root)), None, "another project");
    let line = skew_awaiting_restart(&fx.store, "fxp", S1, Some(&root)).expect("not restarted yet");
    assert!(line.contains("Restart Claude; the evaluation is asked again after the restart"), "{line}");
    assert!(line.contains("eval-fxp-2026-09-28") && line.contains("does not hold the turn"), "{line}");

    let filed = unix_of_timestamp(written[0].filed_at.as_deref().expect("the skewed filing has its time")).unwrap();
    let session_start = |name: &str, at: i64| {
        serde_json::json!({
            "type": "attachment",
            "attachment": {"type": "hook_success", "hookName": name, "hookEvent": "SessionStart", "exitCode": 0},
            "timestamp": crate::time::iso8601_from_unix(at),
            "sessionId": S1,
        })
        .to_string()
    };
    // A start BEFORE the filing, and a compaction after it, restart no tool server.
    main_transcript(&root, S1).raw(&session_start("SessionStart:resume", filed - 3600)).raw(&session_start("SessionStart:compact", filed + 60)).write();
    assert!(skew_awaiting_restart(&fx.store, "fxp", S1, Some(&root)).is_some(), "neither of those is a restart");
    // A resume after it is.
    main_transcript(&root, S1).raw(&session_start("SessionStart:resume", filed + 600)).write();
    assert_eq!(skew_awaiting_restart(&fx.store, "fxp", S1, Some(&root)), None, "restarted: asked normally again");
}

/// Another session's NEWER dead report of the project must not hide this
/// session's own skew-refused one (field test 14, H1): the session is still
/// told to restart, not asked and held again.
#[test]
fn another_sessions_newer_dead_report_does_not_hide_this_sessions_skew() {
    let mut fx = Fx::new();
    let root = fx.root();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    main_transcript(&root, S1).prompt_context(&crate::eval_session::start_note(&start)).write();
    let (block, _) = machine_block_now(&fx, &start);
    let current = format!("; renderer {}", model::gate::MACHINE_RENDERER_REV);
    let skewed = block.replacen(&current, "; renderer 1", 1).replacen("JUDGEMENT: 0 item(s)", "JUDGEMENT: no items", 1);
    let sent = report("eval-fxp-2026-09-28", "fxp", "TLDR: nothing to add.");
    fx.filed_past(&sent, &format!("{skewed}{}", sent.text));
    let mine = fx.stop();
    assert!(mine[0].why.starts_with(model::store::SKEW_WHY), "{}", mine[0].why);

    // The other session files a newer report that does not count either.
    let theirs = report("eval-fxp-2026-09-29", "fxp", "TLDR: also nothing.");
    filed_past_the_gate(&mut fx, S2, &theirs, &theirs.text, "toolu_s2");
    crate::attest::record_write_verifications_in(&mut fx.store, S2, Some(&root));
    let written = validate_new_reports(&mut fx.store, Some(&root), S2);
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(!written[0].valid && !written[0].why.starts_with(model::store::SKEW_WHY), "{}", written[0].why);
    let newest = newest_invalid_report(&fx.store, Some("fxp")).expect("an invalid report");
    assert_eq!(newest.0, "eval-fxp-2026-09-29", "the other session's report is the project's newest dead one");

    let line = skew_awaiting_restart(&fx.store, "fxp", S1, Some(&root)).expect("S1 is still told to restart");
    assert!(line.contains("eval-fxp-2026-09-28"), "names its own report: {line}");
    assert_eq!(skew_awaiting_restart(&fx.store, "fxp", S2, Some(&root)), None, "S2 has no skew of its own");
}

/// A `SessionStart:<how>` record of a session transcript at unix time `at`.
fn session_start_line(how: &str, at: i64, session: &str) -> String {
    serde_json::json!({
        "type": "attachment",
        "attachment": {"type": "hook_success", "hookName": format!("SessionStart:{how}"), "hookEvent": "SessionStart", "exitCode": 0},
        "timestamp": crate::time::iso8601_from_unix(at),
        "sessionId": session,
    })
    .to_string()
}

/// An installed tool server file whose modification time is `at`.
fn mcp_installed_at(dir: &Path, at: i64) -> PathBuf {
    let path = dir.join("mcp.exe");
    std::fs::write(&path, b"mcp").unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(at as u64)).unwrap();
    path
}

/// A session that started before the tool server was replaced is told to
/// restart, with no hold; one that started after it is asked normally; and
/// every unreadable case fails open (field test 14, H1).
#[test]
fn a_session_older_than_the_installed_tool_server_is_told_to_restart_and_a_fresh_one_is_not() {
    let fx = Fx::new();
    let root = fx.root();
    let now = crate::time::now_unix();
    let installed = now - 3600;
    let mcp = mcp_installed_at(fx.dir.path(), installed);

    // Started two hours ago: older than the install an hour ago.
    main_transcript(&root, S1).raw(&session_start_line("startup", now - 7200, S1)).write();
    let line = tool_server_stale(S1, Some(&root), Some(&mcp), None).expect("older than the installed tool server").line;
    assert!(line.contains("Restart Claude; the evaluation is asked again after the restart"), "{line}");
    assert!(line.contains("does not hold the turn"), "{line}");

    // Its LAST start counts, and a compaction is no start.
    main_transcript(&root, S1).raw(&session_start_line("compact", now - 60, S1)).write();
    assert!(tool_server_stale(S1, Some(&root), Some(&mcp), None).is_some(), "a compaction restarts no tool server");
    main_transcript(&root, S1).raw(&session_start_line("resume", now - 1800, S1)).write();
    assert_eq!(tool_server_stale(S1, Some(&root), Some(&mcp), None), None, "resumed after the install: asked normally");

    // A fresh session (started after the install) is asked normally.
    main_transcript(&root, S2).raw(&session_start_line("startup", now - 600, S2)).write();
    assert_eq!(tool_server_stale(S2, Some(&root), Some(&mcp), None), None);

    // Fail open: no transcript, no start record, no tool server, no folder.
    assert_eq!(tool_server_stale(S3, Some(&root), Some(&mcp), None), None, "no transcript");
    main_transcript(&root, S3).prompt_context("nothing about a start").write();
    assert_eq!(tool_server_stale(S3, Some(&root), Some(&mcp), None), None, "no start record");
    assert_eq!(tool_server_stale(S1, Some(&root), Some(&fx.dir.path().join("missing.exe")), None), None, "no tool server");
    assert_eq!(tool_server_stale(S1, None, Some(&mcp), None), None, "no transcripts folder");
    assert_eq!(tool_server_stale(S1, Some(&root), None, None), None, "no tool server path");
}

/// BOTH DIRECTIONS (2026-11-20). A session whose tool server is an older BUILD than the
/// installed one but records the SAME machine-section renderer and filing format gets
/// information, not a ban: its report counts. A different format, or nothing recorded,
/// keeps the strict line (a report filed now would not count).
#[test]
fn an_older_build_with_the_same_report_formats_is_information_and_a_different_format_is_not() {
    let fx = Fx::new();
    let root = fx.root();
    let now = crate::time::now_unix();
    let mcp = mcp_installed_at(fx.dir.path(), now - 3600);
    let db = fx.dir.path().join("thor.db");
    main_transcript(&root, S1).raw(&session_start_line("startup", now - 7200, S1)).write();

    // Nothing recorded by the tool server: strict, as before.
    let gap = tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).expect("older than the installed tool server");
    assert!(!gap.counts && gap.line.contains("would not count") && gap.line.contains("Restart Claude"), "{gap:?}");

    // The same renderer and filing format: information, and it counts.
    note_tool_server_build(&db, S1, now - 7200, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    let gap = tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).expect("still an older build");
    assert!(gap.counts, "{gap:?}");
    assert!(gap.line.starts_with("[THOR] For your information") && gap.line.contains("a report filed now counts"), "{gap:?}");
    assert!(!gap.line.contains("would not count"), "{gap:?}");

    // Another filing format, or another renderer: strict.
    note_tool_server_build(&db, S1, now - 7200, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV + 1);
    assert!(!tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).unwrap().counts, "another filing format");
    note_tool_server_build(&db, S1, now - 7200, model::gate::MACHINE_RENDERER_REV + 1, model::gate::FILING_FORMAT_REV);
    assert!(!tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).unwrap().counts, "another renderer");
    assert_eq!(tool_server_build(&db, S1), Some((model::gate::MACHINE_RENDERER_REV + 1, model::gate::FILING_FORMAT_REV)));
}

/// A resumed session is judged by the build its tool server actually runs: the server records
/// its own start at every resume, so a transcript that still shows only the original start does
/// not make a resumed session "older than the installed one".
#[test]
fn a_resumed_session_is_judged_by_the_start_its_tool_server_reports() {
    let fx = Fx::new();
    let root = fx.root();
    let now = crate::time::now_unix();
    let mcp = mcp_installed_at(fx.dir.path(), now - 3600);
    let db = fx.dir.path().join("thor.db");
    main_transcript(&root, S1).raw(&session_start_line("startup", now - 7200, S1)).write();
    note_tool_server_build(&db, S1, now - 7200, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    assert!(tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)).is_some(), "still the old server");

    // The resume restarted the tool server after the install; the transcript shows no resume record.
    note_tool_server_build(&db, S1, now - 600, model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    assert_eq!(tool_server_started(&db, S1), Some(now - 600));
    assert_eq!(tool_server_stale(S1, Some(&root), Some(&mcp), Some(&db)), None);
}

/// The skew refusal of a filing looks at the two numbers only: another build id or version
/// is no reason to refuse, a different renderer or filing format is.
#[test]
fn a_filing_is_refused_only_for_another_renderer_or_filing_format() {
    let (r, f) = (model::gate::MACHINE_RENDERER_REV, model::gate::FILING_FORMAT_REV);
    let line = |renderer: u32, filing: u32| format!("serve 9.9.9 (build abcdefabcdef, renderer {renderer}, filing {filing})\n");
    assert_eq!(checker_skew_refusal(r, f, Some(&line(r, f))), None, "another build, the same formats");
    assert!(checker_skew_refusal(r, f, Some(&line(r + 1, f))).unwrap().contains("would not count"));
    assert!(checker_skew_refusal(r, f, Some(&line(r, f + 1))).unwrap().contains("filing format"));
    assert_eq!(checker_skew_refusal(r, f, Some(&format!("serve 2.5.0 (build abcdefabcdef, renderer {r})\n"))), None, "an older checker names no filing format");
    assert_eq!(checker_skew_refusal(r, f, None), None, "no checker to ask");
}

// ------------------------------------------- the verdict list does not starve

const OWED: [&str; 6] = ["owed-0", "owed-1", "owed-2", "owed-3", "owed-4", "owed-5"];

/// Six owed rules of `fxp`: `owed-i` was served in `16 - i` sessions, so the
/// most-served come first and the cap (5) leaves `owed-5` out.
fn six_owed_rules(fx: &mut Fx) {
    for (i, id) in OWED.iter().enumerate() {
        let target = Binding::Target { kind: TargetKind::Command, value: format!("tool{i}") };
        let item = rule(id, &format!("fixture rule {id} of fxp"), vec![target], None, "fxp");
        model::store::declare(&mut fx.store, "fixture", "fixture", "fixture", &item).unwrap();
        serve_in_sessions(fx, id, "old", 16 - i);
    }
}

fn serve_in_sessions(fx: &mut Fx, id: &str, prefix: &str, n: usize) {
    for k in 0..n {
        let session = format!("{prefix}-{k}");
        fx.store.append_event(&session, &session, model::store::ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, id, None, r#"{"served_at":"2026-11-17T10:00:00Z","trigger":"git push origin main"}"#).unwrap();
    }
}

fn list_for(fx: &Fx, session: &str) -> Vec<String> {
    let tip = fx.store.get_next_seq().unwrap() - 1;
    model::store::evaluation_judgement_list(&fx.store, Some("fxp"), session, tip)
}

fn counting_report_skipping_the_list(fx: &mut Fx, session: &str, id: &str) {
    let root = fx.root();
    valid_filing(&mut fx.store, &root, session, &report(id, "fxp", "TLDR: skipped what it could not judge."), &format!("toolu_{id}"));
}

/// FIELD TEST 2026-11-18: a not-judgeable skip settled an item for one filing
/// only, so the same five most-served items came back at every evaluation and
/// the rest were never reached. FIELD TEST 2026-11-25: an item whose firings
/// carry no place was skipped by every evaluation of every project and came
/// back each time. An item a counting report skipped since its last verdict
/// now waits until it fires again: only then is there something new to judge.
#[test]
fn an_item_skipped_in_a_counting_report_waits_until_it_fires_again() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    assert_eq!(list_for(&fx, S2), OWED[..5], "fixture sanity: the cap leaves owed-5 out");
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1");
    assert_eq!(list_for(&fx, S2), [OWED[5]], "owed-5 has its turn; the skipped ones did not fire since");
    serve_in_sessions(&mut fx, OWED[2], "later", 1);
    assert_eq!(list_for(&fx, S2), [OWED[5], OWED[2]], "owed-2 fired again after the skip: it is back");
}

#[test]
fn a_later_verdict_clears_the_skip() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1");
    let root = fx.root();
    crate::attest::fixture::attested_mark(&mut fx.store, &root, S3, OWED[0], false, "toolu_mark0");
    serve_in_sessions(&mut fx, OWED[0], "new", 17);
    assert_eq!(list_for(&fx, S2)[..2], [OWED[0], OWED[5]], "owed again after the verdict, and not skipped since: most-served first");
}

#[test]
fn an_item_the_evaluating_session_saw_fire_is_still_listed_first_even_if_skipped() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1");
    // S2 itself is served owed-4 (skipped earlier): it has its own context now.
    fx.store.append_event(S2, S2, model::store::ASSISTANT_DELIVERY_ACTOR, EventKind::ItemServed, OWED[4], None, "{}").unwrap();
    assert_eq!(list_for(&fx, S2), [OWED[4], OWED[5]], "owed-4 fired here after its skip; the other skipped ones did not fire since");
}

#[test]
fn with_every_owed_item_skipped_and_none_fired_since_the_list_is_empty_until_one_fires() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1"); // skips 0..=4
    counting_report_skipping_the_list(&mut fx, S2, "eval-fxp-2"); // skips 5
    assert!(list_for(&fx, S3).is_empty(), "nothing fired since its skip: nothing new to judge");
    serve_in_sessions(&mut fx, OWED[3], "later", 1);
    serve_in_sessions(&mut fx, OWED[1], "later", 1);
    assert_eq!(list_for(&fx, S3), [OWED[1], OWED[3]], "the ones that fired again, most-served first");
}

// ------------------------------------------- the empty evaluation, settled by THOR

#[test]
fn an_empty_evaluation_is_settled_by_thor_and_counts() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let record = settle_empty_evaluation(&mut fx.store, &start).expect("nothing on any list: settled");
    assert!(record.valid, "{record:?}");
    let counted = model::store::newest_valid_evaluation(&fx.store, Some("fxp")).expect("it counts");
    assert_eq!(counted.report, record.report);
    assert!(model::store::open_evaluation_start(&fx.store, S1, "fxp").is_none(), "its evaluation is closed");
    let (event, item) = model::store::filing_event(&fx.store, &record.report).unwrap();
    assert_eq!(event.actor, model::store::EVAL_MACHINE_ACTOR);
    assert!(item.text.contains(MACHINE_FILED_LINE), "{}", item.text);
    assert_eq!(project_rot(&fx.store, "fxp"), None, "a clean project: the weekly rhythm");
}

/// One unanswered THOR bug candidate that was offered its last time kept EVERY project on the
/// daily rhythm until the next install.
#[test]
fn an_exhausted_bug_candidate_is_no_rot_but_a_waiting_one_is() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    settle_empty_evaluation(&mut fx.store, &start).expect("a counting evaluation");
    assert_eq!(project_rot(&fx.store, "fxp"), None, "a clean project");
    crate::thor_bugs::write_mode(&fx.db, crate::bug_report::Mode::Release).unwrap();
    crate::thor_bugs::add(&fx.db, crate::thor_bugs::hook_launch_finding("Stop", 126));
    assert!(project_rot(&fx.store, "fxp").is_some_and(|why| why.contains("THOR bug candidate")), "a waiting candidate is rot");
    let now = crate::time::now_unix();
    assert!(crate::thor_bugs::nudge_for_session(&fx.db, "s1", now).is_some());
    assert!(crate::thor_bugs::nudge_for_session(&fx.db, "s2", now + crate::thor_bugs::RENUDGE_AFTER_SECONDS + 1).is_some());
    assert_eq!(project_rot(&fx.store, "fxp"), None, "offered its last time: no rot");
}

#[test]
fn an_item_on_any_list_keeps_the_ask_and_nothing_is_filed() {
    let mut fx = Fx::new();
    let mut start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    start.frozen.open_points.push("some-point".to_string());
    assert!(settle_empty_evaluation(&mut fx.store, &start).is_none());
    let mut start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    start.frozen.judgement.push("some-rule".to_string());
    assert!(settle_empty_evaluation(&mut fx.store, &start).is_none());
    assert!(model::store::newest_valid_evaluation(&fx.store, Some("fxp")).is_none());
    assert!(fx.store.events_of_kinds_by_actor(&[EventKind::FactCreated], model::store::EVAL_MACHINE_ACTOR).unwrap().iter().all(|e| e.entity_id.starts_with("evaluation-start-")));
}

#[test]
fn a_thor_filed_report_cannot_be_forged_through_the_tool() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let f = fx.store.get_next_seq().unwrap() - 1;
    let section = model::store::render_machine_section(&fx.store, &start, f);
    let mut forged = report("eval-fxp-forged", "fxp", "x");
    forged.text = format!("{section}\n\n{}\n{MACHINE_FILED_LINE}\n", model::gate::AGENT_SECTION_BEGIN);
    // The tool's own actors may not write as THOR itself.
    assert!(model::store::declare(&mut fx.store, S1, S1, model::store::EVAL_MACHINE_ACTOR, &forged).is_err());
    // A write by any other actor, with THOR's text, is no THOR call and does not count.
    fx.raw(S1, EventKind::FactCreated, &forged, None);
    let checked = check(&fx.store, "eval-fxp-forged", None);
    assert!(!checked.record.expect("a record").valid);
    assert!(model::store::newest_valid_evaluation(&fx.store, Some("fxp")).is_none());
}

#[test]
fn the_validator_refuses_a_report_by_thor_whose_evaluation_had_something_on_a_list() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S2, "fxp");
    assert!(!start.frozen.judgement.is_empty(), "fixture sanity: an item is on the list");
    let f = fx.store.get_next_seq().unwrap() - 1;
    let section = model::store::render_machine_section(&fx.store, &start, f);
    let mut item = report("eval-fxp-early", "fxp", "x");
    item.text = format!("{section}\n\n{}\n{MACHINE_FILED_LINE}\n", model::gate::AGENT_SECTION_BEGIN);

    file_as_thor_for_test(&mut fx.store, S2, &item);
    let record = check(&fx.store, "eval-fxp-early", None).record.expect("a record");
    assert!(!record.valid && record.why.contains("something was on a list"), "{record:?}");
}

#[test]
fn a_report_by_thor_with_text_of_its_own_below_the_section_is_not_accepted() {
    let mut fx = Fx::new();
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let f = fx.store.get_next_seq().unwrap() - 1;
    let section = model::store::render_machine_section(&fx.store, &start, f);
    let mut item = report("eval-fxp-early", "fxp", "x");
    item.text = format!("{section}\n\n{}\n{MACHINE_FILED_LINE}\nmore text of its own\n", model::gate::AGENT_SECTION_BEGIN);

    file_as_thor_for_test(&mut fx.store, S1, &item);
    assert!(!check(&fx.store, "eval-fxp-early", None).record.expect("a record").valid);
}

// ------------------------------------------- the weekly rhythm: what was left open

/// FIELD CASE 2026-11-25: every project stayed on the daily rhythm for ever,
/// because the rot check counted what the last evaluation STARTED with. It now
/// counts what that evaluation LEFT open.
#[test]
fn an_evaluation_that_started_with_items_and_settled_them_leaves_the_project_weekly() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    counting_report_skipping_the_list(&mut fx, S1, "eval-fxp-1");
    let counted = model::store::newest_valid_evaluation(&fx.store, Some("fxp")).expect("it counts");
    let start = model::store::evaluation_starts_of_session(&fx.store, S1)
        .into_iter()
        .find(|s| Some(s.frozen.started_seq) == counted.started_seq)
        .expect("its start");
    assert!(!start.frozen.judgement.is_empty(), "fixture sanity: it started with a verdict list");
    // The fixture rules themselves have no verdict of their own (another
    // branch of `project_rot`); this one is about what the evaluation left.
    assert_eq!(left_open(&fx.store, &start, &counted.report), None, "everything on its list was answered");
    let why = project_rot(&fx.store, "fxp").unwrap_or_default();
    assert!(!why.contains("started with"), "the start's list size no longer decides: {why}");
}

#[test]
fn one_item_left_without_a_verdict_keeps_the_project_daily_and_is_named() {
    let mut fx = Fx::new();
    six_owed_rules(&mut fx);
    let start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    assert!(start.frozen.judgement.len() >= 2, "fixture sanity: {:?}", start.frozen.judgement);
    let mut filed = report("eval-fxp-1", "fxp", "TLDR: skipped most of it.");
    let (left, rest) = start.frozen.judgement.split_first().unwrap();
    for id in rest {
        filed.tags.push(format!("{}{id}:the fixture could not judge it", model::store::NOT_JUDGEABLE_TAG_PREFIX));
    }
    fx.raw(S1, EventKind::FactCreated, &filed, None);
    let why = left_open(&fx.store, &start, "eval-fxp-1").expect("one item has no answer");
    assert!(why.contains("1 item(s) without a verdict") && why.contains(left.as_str()), "{why}");
    let mut all = report("eval-fxp-2", "fxp", "TLDR: skipped all of it.");
    for id in &start.frozen.judgement {
        all.tags.push(format!("{}{id}:the fixture could not judge it", model::store::NOT_JUDGEABLE_TAG_PREFIX));
    }
    fx.raw(S1, EventKind::FactCreated, &all, None);
    assert_eq!(left_open(&fx.store, &start, "eval-fxp-2"), None, "skipped with a reason: answered");
}

#[test]
fn an_owner_queue_open_point_alone_does_not_keep_the_project_daily() {
    let mut fx = Fx::new();
    let mut start = crate::attest::fixture::quiet_start(&mut fx.store, S1, "fxp");
    let mut pass = start.frozen.machine.clone().unwrap_or_default();
    pass.points.push(model::store::MachinePoint {
        id: "fixture-point".to_string(),
        blocker: model::store::MachineBlocker::of(&model::store::Blocker::NoWorkingCopy { project: "fxp".to_string() }),
        rules: Vec::new(),
        carried_by: Vec::new(),
    });
    start.frozen.machine = Some(pass);
    fx.raw(S1, EventKind::FactCreated, &report("eval-fxp-1", "fxp", "TLDR: nothing to do but the owner's point."), None);
    assert_eq!(left_open(&fx.store, &start, "eval-fxp-1"), None);
}
