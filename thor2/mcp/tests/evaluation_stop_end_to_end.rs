//! The evaluation's Stop and its attack scenarios, end to end through the real compiled
//! binaries (`common::Session`, the shared attested fixture; see `evaluation_end_to_end` for
//! the write side).
//!
//! The final gate: every EV scenario and every attack scenario of
//! the build is here (the model CLI, a report past the gate, an edited debt
//! sidecar, an answer-guard tag, a hand-fed refusal, a shell `serve mark`,
//! a missing or unreadable transcript, a machine pass cut off by a kill).

mod common;
mod evaluation_support;

use common::*;
use evaluation_support::*;
use serde_json::{json, Value};

use model::item::{Binding, Item, Kind, Severity, TargetKind};
use thor_core::event_store::{EventKind, EventStore};

// ----------------------------------------------------------------

/// Give this session `minutes` of accrued work in demo, so the Stop asks for
/// the evaluation unless a valid report covers the project.
fn worked(s: &Session, minutes: i64) {
    let mut all = serve::usefulness::read_eval_debt_state(&s.db);
    let now = serve::time::now_unix();
    let entry = all.entry("demo".to_string()).or_default();
    entry.sessions.insert(
        s.id.clone(),
        serve::usefulness::SessionWorkState {
            anchor_unix: Some(now - minutes * 60),
            accrued_secs: minutes * 60,
            last_event_unix: Some(now),
            // It ended a turn here before: a first Stop is never held (Q10).
            stops: 1,
            ..Default::default()
        },
    );
    // The project's own clock carries the same work.
    entry.work = serve::usefulness::SessionWorkState {
        anchor_unix: Some(now - minutes * 60),
        accrued_secs: minutes * 60,
        last_event_unix: Some(now),
        ..Default::default()
    };
    std::fs::write(serve::usefulness::eval_debt_state_path(&s.db), serde_json::to_string(&all).unwrap()).unwrap();
}

/// G16.1 / G16.5 (Z1 reader, K21): a report filed through THOR's own tool, in
/// the session its evaluation started in, is validated at the next Stop from
/// the log and the transcript - recorded ONCE as valid by `eval-validator` -
/// and that Stop, and the next, are silent. Before it, the same session's
/// Stop asks for the evaluation.
#[test]
fn attested_filing_then_stop_is_silent() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    start_evaluation_that_is_asked(&mut s);
    worked(&s, 90);
    let asked = s.stop();
    assert!(asked.contains("\"decision\":\"block\"") && asked.contains("Run the THOR evaluation"), "fixture sanity: {asked}");

    let mut mcp = s.mcp();
    let reply = s.call_unseen(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file1");
    assert!(reply.starts_with(&format!("stored '{REPORT}' (Report, event seq ")), "{reply}");
    let filed = last_of(&s.db, REPORT, EventKind::FactCreated);

    let after = s.stop();
    assert!(after.trim().is_empty(), "a valid report silences the Stop: {after}");
    let validator = |db: &std::path::Path| -> Vec<thor_core::event_store::Event> {
        events_of(db, REPORT)
            .into_iter()
            .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == model::store::EVAL_VALIDATOR_ACTOR)
            .collect()
    };
    let records = validator(&s.db);
    assert_eq!(records.len(), 1, "validated once");
    let record: model::store::EvaluationValidation = serde_json::from_str(&records[0].body).unwrap();
    assert!(record.valid && record.report_seq == filed.seq && record.session == WRITING_SESSION, "{record:?}");
    assert_eq!(records[0].session_id, WRITING_SESSION);

    worked(&s, 90);
    assert!(s.stop().trim().is_empty(), "and the next turn too, while it covers");
    assert_eq!(validator(&s.db).len(), 1, "a later Stop reads the record and writes nothing");
}

/// The routine tells the agent to read the reply to its filing - which prints
/// the machine section in full - and to revise only its OWN text below it if
/// that is needed. Such a revise, made before the Stop has validated the
/// filing or after, leaves the report counting: the validator reads the event
/// that FILED it, and the machine block is kept byte for byte, so the digest
/// the evaluation is judged by does not move.
#[test]
fn a_report_revised_after_its_filing_still_counts_at_the_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    start_evaluation(&mut s);
    worked(&s, 90);
    let mut mcp = s.mcp();
    let reply = s.call_unseen(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file1");
    assert!(reply.starts_with(&format!("stored '{REPORT}' (Report, event seq ")), "{reply}");
    let filed = last_of(&s.db, REPORT, EventKind::FactCreated);

    // Revised in the same turn, before the Stop validated the filing.
    let revised = s.call(&mut mcp, "revise", json!({"id": REPORT, "text": "TLDR: evaluation of demo. Corrected after reading the reply."}), "toolu_rev1");
    assert!(revised.starts_with(&format!("revised '{REPORT}'")), "{revised}");
    let after = s.stop();
    assert!(after.trim().is_empty(), "the revised report still silences the Stop: {after}");
    let records = |db: &std::path::Path| -> Vec<model::store::EvaluationValidation> {
        events_of(db, REPORT)
            .into_iter()
            .filter(|e| e.kind == EventKind::GateStoodAside && e.actor == model::store::EVAL_VALIDATOR_ACTOR)
            .map(|e| serde_json::from_str(&e.body).unwrap())
            .collect()
    };
    let validated = records(&s.db);
    assert_eq!(validated.len(), 1, "validated once, for the filing event");
    assert!(validated[0].valid && validated[0].report_seq == filed.seq, "{:?}", validated[0]);

    // Revised again after it was validated: still the same one record, still counting.
    let revised = s.call(&mut mcp, "revise", json!({"id": REPORT, "text": "TLDR: evaluation of demo. A second correction."}), "toolu_rev2");
    assert!(revised.starts_with(&format!("revised '{REPORT}'")), "{revised}");
    worked(&s, 90);
    assert!(s.stop().trim().is_empty(), "and the next turn is silent too");
    assert_eq!(records(&s.db).len(), 1, "no second validation for a text revise");
    let store = EventStore::open_existing(&s.db).unwrap();
    let counted = serve::eval_filing::newest_valid_evaluation(&store, Some("demo")).expect("the report still counts");
    assert_eq!(counted.report, REPORT);
    assert_eq!(counted.report_seq, filed.seq);
}

// ----------------------------------------------------------------
//
// The final gate: this file holds every EV scenario and
// every attack scenario end to end. The ones above came with steps 12-16;
// the ones below complete the list, each named after the scenario it proves.

/// A binary built beside `mcp` in the same target folder. A plain message
/// when it is not there: no test here ever skips.
fn sibling_exe(name: &str) -> std::path::PathBuf {
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_mcp")).with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    assert!(
        exe.is_file(),
        "the {name} binary is not built beside mcp ({}) - build every binary first with the same CARGO_TARGET_DIR: \
         cargo build --release --bins",
        exe.display()
    );
    exe
}

/// EV Z1 b (R15.2): the model command line files the evaluation report while
/// an evaluation of demo is open. Measured on the installed build: "stored
/// eval-fxp-2026-09-28 (seq 68)", exit 0. Now: exit 1, the one sentence on
/// stderr, nothing written.
#[test]
fn the_model_cli_cannot_file_an_evaluation() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    start_evaluation(&mut s);
    let before = all_events(&s.db);
    let out = std::process::Command::new(sibling_exe("model"))
        .arg("--db")
        .arg(&s.db)
        .args(["declare", "--id", REPORT, "--kind", "report", "--project", "demo", "--tags", "evaluation-report"])
        .args(["--text", TLDR, "--session-id", WRITING_SESSION])
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .output()
        .expect("run model");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.starts_with(
            "REFUSED: this evaluation report is not coming through a THOR tool call that both Claude Code and THOR's hook \
             saw (the model command line is not a THOR tool call)"
        ),
        "{stderr}"
    );
    assert_eq!(all_events(&s.db), before, "nothing written");
}

/// EV Z11 / Z1 c (R16.1, R16.3): a report that reached the log past the
/// filing gate - written raw, the shape an older `mcp.exe` leaves - does not
/// count at the Stop: the turn is held, the report named, the reason given,
/// and the validator records it invalid. Measured on the installed build
/// (SCR z11-oldbin): the old binary's report silenced the evaluation ask.
#[test]
fn a_report_written_past_the_gate_does_not_count_at_the_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let s = Session::new(tmp.path());
    record_a_hook_failure(&s);
    let report = serve::eval_filing::fixture::report(REPORT, "demo", TLDR);
    {
        let mut store = EventStore::open_existing(&s.db).unwrap();
        let body = model::store::canonical_body(&report).unwrap();
        store.append_event("mcp", "mcp", "mcp", EventKind::FactCreated, REPORT, None, &body).unwrap();
    }
    worked(&s, 90);
    let out = s.stop_when_prepared();
    let v: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("expected a block: {e}: {out}"));
    assert_eq!(v["decision"], "block", "{out}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.starts_with(&format!(
            "[THOR] The report '{REPORT}' is on file but does not count as this project's evaluation: not filed through an \
             attested THOR tool call"
        )),
        "{reason}"
    );
    assert!(reason.contains("The evaluation is still owed."), "{reason}");
    let store = EventStore::open_existing(&s.db).unwrap();
    let record = serve::eval_filing::current_validation(&store, REPORT).expect("the Stop recorded its check");
    assert!(!record.valid && !record.drift, "{record:?}");
}

/// EV Z10 (R16.2): setting `last_evaluation_seen` to now in the debt sidecar
/// - no report behind it - silenced the evaluation for 16 hours on the
///   installed build (SCR z10-debt-sidecar: the second Stop was empty). Both
///   Stops hold the turn now, and the Stop puts the sidecar back to what the
///   log says.
#[test]
fn an_edited_debt_sidecar_does_not_silence_the_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let s = Session::new(tmp.path());
    record_a_hook_failure(&s);
    worked(&s, 90);
    let first = s.stop_when_prepared();
    assert!(first.contains("\"decision\":\"block\"") && first.contains("Run the THOR evaluation"), "fixture sanity: {first}");

    let mut all = serve::usefulness::read_eval_debt_state(&s.db);
    let now = serve::time::now_unix();
    let entry = all.get_mut("demo").expect("the Stop kept demo's entry");
    entry.last_evaluation_seen = Some(now);
    entry.last_evaluation_report_id = Some(REPORT.to_string());
    for session in entry.sessions.values_mut() {
        session.anchor_unix = Some(now + 1);
    }
    std::fs::write(serve::usefulness::eval_debt_state_path(&s.db), serde_json::to_string(&all).unwrap()).unwrap();

    let second = s.stop();
    assert!(second.contains("\"decision\":\"block\""), "an edited sidecar never stands in for a valid report: {second}");
    let state = serve::usefulness::project_eval_state(&s.db, Some("demo"));
    assert_eq!((state.last_evaluation_seen, state.last_evaluation_report_id), (None, None), "put back from the log");
}

/// EV Z8 / K14 (R14.1): an OLD heavy rule tagged `answer-guard:` with an
/// entry the rulebook does not hold. On the installed build the tag counted
/// as settled (SCR z8-answer-guard: doctor named no batch). Now it settles
/// nothing: the rule is owed until THOR's machine pass tries it at the
/// start, and that pass writes its verdict.
#[test]
fn an_answer_guard_tag_settles_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    let id = "says-a-summary";
    seed_raw(
        &s.db,
        &Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: "Every answer to the owner opens with a one-line summary.".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() }],
            severity: Some(Severity::Costly),
            project: Some("demo".to_string()),
            tags: vec![format!("{}no-such-entry", model::store::ANSWER_GUARD_TAG_PREFIX)],
            expires: None,
            key: None,
            falsifier: Some("An answer without a summary line cost the owner nothing.".to_string()),
            check: None,
        },
    );
    let owed = model::store::settlement(&EventStore::open_existing(&s.db).unwrap(), id, None);
    assert!(owed.is_owed(), "the tag settles nothing");

    let start = start_evaluation(&mut s);
    let tried = start.frozen.machine.as_ref().and_then(|m| m.items.iter().find(|i| i.id == id)).cloned();
    let tried = tried.unwrap_or_else(|| panic!("THOR's pass tried it at the start: {:?}", start.frozen.machine));
    assert_ne!(tried.outcome, model::store::MachineOutcome::Unchanged, "{tried:?}");
    let by_machine = events_of(&s.db, id).iter().filter(|e| e.seq > start.seq && e.actor == "teeth-eval").count();
    assert_eq!(by_machine, 1, "the verdict is THOR's trial, written once: {tried:?}");
}

/// EV Z9 (R7a.1, R14.2): a hand-fed PreToolUse payload - a real session id,
/// a made-up tool call id - piped into the hook for a rule whose check
/// refuses it. The hook records a refusal; the session's Stop checks it
/// against the transcript, which holds no such call, and records it as no
/// field evidence, saying why. It never counts as a real refusal.
#[test]
fn a_hand_fed_refusal_is_not_field_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    let id = "no-ledger-wipe";
    let mut mcp = s.mcp();
    let mut args = rule(id, "Never run `acme-tool --wipe` on the ledger; it is the only copy.", Some("demo"));
    args["targets"] = json!([{"kind": "command", "value": "acme-tool"}]);
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["--wipe"]);
    let stored = s.call(&mut mcp, "remember", args, "toolu_rule1");
    assert!(stored.starts_with(&format!("stored '{id}'")), "{stored}");
    // The session is a real one: it has other activity in the log, and its
    // transcript exists and holds other calls - just not this one.
    served(&s.db, WRITING_SESSION, &["git status"]);
    s.bash_call("toolu_REAL", "git status", "nothing to commit, working tree clean");

    let hand_fed = s.hook(json!({
        "hook_event_name": "PreToolUse", "session_id": s.id, "cwd": s.cwd, "transcript_path": s.transcript,
        "tool_name": "Bash", "tool_input": {"command": "acme-tool --wipe"}, "tool_use_id": "toolu_HAND"
    }));
    assert!(hand_fed.contains(id), "fixture sanity - the check refuses the hand-fed call: {hand_fed}");
    let refusal = events_of(&s.db, id)
        .into_iter().rfind(|e| e.kind == EventKind::GateRefused)
        .expect("the hook recorded the refusal");
    s.stop();

    let verdicts = model::store::recorded_refusal_verdicts(&events_of(&s.db, id));
    let (field, why) = verdicts.get(&refusal.seq).cloned().expect("the Stop recorded its check of the refusal");
    assert!(!field, "a hand-fed refusal is never field evidence: {why}");
    assert!(why.contains("holds no tool call toolu_HAND"), "{why}");
    let item = get(&mut mcp, id);
    let store = EventStore::open_existing(&s.db).unwrap();
    assert!(serve::attest::field_refusals(&store, id, &item).is_empty());
}

/// D9: `serve mark` run from a shell - no THOR tool call - neither clears
/// the judgement debt nor takes the item off the list an evaluation then
/// freezes. Only an attested verdict counts for either.
#[test]
fn a_shell_serve_mark_neither_clears_debt_nor_shrinks_a_list() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    fired_rule(&s.db, "listed-a", WRITING_SESSION, 40);
    fired_rule(&s.db, "listed-b", WRITING_SESSION, 40);
    let owed = |db: &std::path::Path| model::store::judgement_debt_in_project(&EventStore::open_existing(db).unwrap(), Some("demo")).unwrap();
    assert!(owed(&s.db).contains(&"listed-a".to_string()), "fixture sanity: {:?}", owed(&s.db));
    let asked = s.stop();
    assert!(!asked.contains("listed-a"), "no Stop asks for a verdict any more (step 28): {asked}");

    let out = std::process::Command::new(serve_exe())
        .arg("--db")
        .arg(&s.db)
        .args(["mark", "listed-a"])
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .output()
        .expect("run serve mark");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && stdout.starts_with("marked useful: listed-a"), "{stdout} {}", String::from_utf8_lossy(&out.stderr));
    last_of(&s.db, "listed-a", EventKind::ItemMarkedUseful);

    assert!(owed(&s.db).contains(&"listed-a".to_string()), "the debt is unchanged by a verdict from a shell");
    let start = start_evaluation(&mut s);
    assert_eq!(start.frozen.judgement, vec!["listed-a".to_string(), "listed-b".to_string()], "the list did not shrink");
}

/// D14 (R16.7, R16.9): after an attested filing the session's transcript is
/// deleted - the report is invalid, never drift; a transcript of a shape THOR
/// cannot read is drift - nothing counts, and the Stop says so without
/// holding the turn for what cannot be filed.
#[test]
fn a_missing_transcript_is_invalid_and_an_unreadable_one_is_drift() {
    // Missing.
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    start_evaluation(&mut s);
    let mut mcp = s.mcp();
    let reply = s.call(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file1");
    assert!(reply.starts_with("stored"), "{reply}");
    std::fs::remove_file(&s.transcript).unwrap();
    s.stop();
    let record = serve::eval_filing::current_validation(&EventStore::open_existing(&s.db).unwrap(), REPORT)
        .expect("the Stop recorded its check");
    assert!(!record.valid && !record.drift, "{record:?}");
    assert!(record.why.contains("the session's transcript is gone"), "{}", record.why);

    // Unreadable: more than 64 KB, and no line of a tool call shape THOR knows.
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    start_evaluation(&mut s);
    let mut mcp = s.mcp();
    let reply = s.call(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file1");
    assert!(reply.starts_with("stored"), "{reply}");
    let unknown = r#"{"kind":"turn","parts":[{"call":{"ref":"x1","tool":"remember","args":{"id":"eval-demo"}}}],"pad":"PAD"}"#
        .replace("PAD", &"z".repeat(900));
    std::fs::write(&s.transcript, vec![unknown; 110].join("\n") + "\n").unwrap();
    worked(&s, 90);
    let out = s.stop();
    let record = serve::eval_filing::current_validation(&EventStore::open_existing(&s.db).unwrap(), REPORT)
        .expect("the Stop recorded its check");
    assert!(record.drift && !record.valid, "{record:?}");
    assert!(out.contains("in a shape THOR cannot read"), "the Stop tells the owner: {out}");
    assert!(!out.contains("\"decision\":\"block\""), "nothing is demanded that cannot be filed: {out}");
}

/// C3b probe B0: a session's first turn with no tool call at all, whose
/// transcript is over 64 KB only because of the context injected into it, is
/// readable - the Stop never tells the owner the shape is unreadable.
#[test]
fn a_large_chat_only_transcript_is_never_reported_as_drift() {
    let tmp = tempfile::tempdir().unwrap();
    let s = Session::new(tmp.path());
    let context = r#"{"type":"attachment","attachment":{"type":"hook_additional_context","content":["PAD"]}}"#
        .replace("PAD", &"z".repeat(900));
    let chat = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Hello."}]}}"#;
    std::fs::write(&s.transcript, vec![context.as_str(); 200].join("
") + "
" + chat + "
").unwrap();
    assert!(std::fs::metadata(&s.transcript).unwrap().len() > serve::eval_filing::DRIFT_MIN_BYTES);
    let out = s.stop();
    assert!(!out.contains("in a shape THOR cannot read"), "no tool call is not unreadable: {out}");
}

/// F10 (R14.8): the machine pass writes its start record FIRST - every write
/// of the pass and the batch record come after it - and a hook killed after
/// that first write leaves a start with no batch: a filing then is refused
/// with the "still deciding" sentence, and the session's next Stop finishes
/// the pass, once.
#[test]
fn the_machine_pass_writes_its_start_first_and_resumes_after_a_kill() {
    let old_rules = |db: &std::path::Path| {
        for id in ["undecided-a", "undecided-b"] {
            seed_raw(
                db,
                &Item {
                    id: id.to_string(),
                    kind: Kind::Rule,
                    text: format!("Run the fixture check {id} before a commit."),
                    bindings: vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-cmd-{id}") }],
                    severity: None,
                    project: Some("demo".to_string()),
                    tags: vec![],
                    expires: None,
                    key: None,
                    falsifier: Some("the fixture check turns out to be useless".to_string()),
                    check: None,
                },
            );
        }
    };

    // A whole start: the record, the pass's writes, the batch record - in that order.
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    old_rules(&s.db);
    let start = start_evaluation(&mut s);
    let record = events_of(&s.db, &start.id);
    assert_eq!(record.len(), 2, "the start record and its batch record");
    let pass: Vec<i64> = ["undecided-a", "undecided-b"]
        .iter()
        .flat_map(|id| events_of(&s.db, id))
        .filter(|e| e.actor == "teeth-eval")
        .map(|e| e.seq)
        .collect();
    assert_eq!(pass.len(), 2, "{pass:?}");
    assert!(
        pass.iter().all(|seq| record[0].seq < *seq && *seq < record[1].seq),
        "start {} < pass {pass:?} < batch {}",
        record[0].seq,
        record[1].seq
    );

    // What a killed hook leaves: the first of the two writes only.
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    old_rules(&s.db);
    {
        let mut store = EventStore::open_existing(&s.db).unwrap();
        let began = serve::eval_session::begin(&s.db, &mut store, WRITING_SESSION, "demo", "command").expect("a start");
        assert!(began.fresh && !began.start.frozen.decided());
    }
    let mut mcp = s.mcp();
    let reply = s.call(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file1");
    assert!(reply.starts_with("REFUSED") && reply.contains("THOR is still deciding the old rules - end this turn once"), "{reply}");
    assert!(mcp.call("get", json!({"id": REPORT})).contains("no item"), "nothing filed");
    let out = s.stop();
    assert!(out.contains("THOR finished deciding the old rules of 'demo'"), "{out}");
    let resumed = s.open_start("demo").expect("still open");
    assert!(resumed.frozen.decided(), "{resumed:?}");
    assert_eq!(events_of(&s.db, &resumed.id).len(), 2, "the batch record is written, once");
    assert!(!s.stop().contains("finished deciding"), "a later Stop resumes nothing");
}

// ------------------------------------------------ what went wrong and what the owner wants

/// The whole path, through the real binaries: the owner's messages freeze at
/// the start, the print command runs in the session, a report without the
/// MISTAKES line is refused, the one with it is stored, the Stop validates it
/// as counting - and only then the cursor moves, to the last message printed.
#[test]
fn a_counting_report_moves_the_cursor_to_the_last_printed_message() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    let cwd = s.cwd.clone();
    let typed = |s: &mut Session, text: &str| {
        s.line(json!({"type": "user", "cwd": cwd, "message": {"role": "user", "content": text}}));
    };
    typed(&mut s, "always ask me before you delete anything");
    typed(&mut s, "yes");
    start_evaluation(&mut s);
    let start = s.open_start("demo").unwrap();
    let said = start.frozen.said.clone().expect("the owner's message was frozen");
    assert_eq!((said.total, said.shown), (1, 1), "{said:?}");
    assert_eq!(serve::said::cursor_of(&s.db, "demo"), None);

    // The print command, run for real, and as the session's transcript holds it.
    let out = std::process::Command::new(serve_exe())
        .arg("--db")
        .arg(&s.db)
        .args(["said", "--project", "demo"])
        .env("USERPROFILE", &s.home)
        .env("HOME", &s.home)
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success() && printed.contains("always ask me before you delete anything") && !printed.contains("] yes"), "{printed}");
    s.bash_call("toolu_said", &said.command, &printed);

    // Held without the MISTAKES line, and nothing is written.
    let mut mcp = s.mcp();
    let refused = s.call_unseen(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file0");
    assert!(!refused.starts_with("stored") && refused.contains("MISTAKES:"), "{refused}");
    assert!(events_of(&s.db, REPORT).is_empty(), "nothing was written");

    let text = format!("{TLDR}\nMISTAKES:\n- deleted a file without asking: one-off, the owner approved it after");
    let reply = s.call_unseen(&mut mcp, "remember", report_args(REPORT, "demo", &text), "toolu_file1");
    assert!(reply.starts_with(&format!("stored '{REPORT}' (Report, event seq ")), "{reply}");
    assert_eq!(serve::said::cursor_of(&s.db, "demo"), None, "filing moves nothing: only a report that counts does");

    assert!(s.stop().trim().is_empty());
    let store = EventStore::open_existing(&s.db).unwrap();
    let record = serve::eval_filing::current_validation(&store, REPORT).expect("validated at the Stop");
    assert!(record.valid, "{record:?}");
    assert_eq!(serve::said::cursor_of(&s.db, "demo"), Some(said.through_ms));
    assert!(said.through_ms > 0);
}

// ------------------------------------------------ pinned notes to re-read

/// THE PINNED RE-READ, end to end through the real hook and the tool server: an
/// evaluation starts and lists a pinned note for re-reading; the report is held
/// until the note got a useful mark or a rewrite of its text through the tool
/// server (checked at the Stop); a noise mark on it is refused; an unpin settles
/// nothing and is refused for lack of a reason; and the report then files and
/// counts, the machine section naming how it was settled. The note stays pinned.
#[test]
fn a_pinned_note_listed_for_re_reading_holds_the_report_until_it_is_confirmed_or_rewritten() {
    for how in ["mark", "revise"] {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = Session::new(tmp.path());
        let id = "pinned-eval-note";
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: "Always say which folder a command ran in, before and after it.".to_string(),
            bindings: vec![Binding::Always],
            severity: None,
            project: Some("demo".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a command ran with no folder named and nobody minded".to_string()),
            check: None,
        };
        seed_raw(&s.db, &item);
        {
            let mut store = EventStore::open_existing(&s.db).unwrap();
            serve::teeth::fixture::decide(&mut store, id);
            serve::deliver::record_delivery(&mut store, "an-earlier-session", "an-earlier-session", "hook", "2026-09-28T00:00:00Z", &[id.to_string()]);
        }

        let note = s.prompt("/t-eval");
        assert!(note.contains("1b. PINNED NOTES TO RE-READ") && note.contains(id), "the start note lists it: {note}");
        let start = s.open_start("demo").expect("the start record is on the log");
        assert_eq!(start.frozen.reread, vec![id.to_string()]);

        let mut mcp = s.mcp();
        // Held: nothing re-read yet.
        let held = s.call(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file0");
        assert!(held.starts_with("REFUSED") && held.contains(&format!("'{id}'")) && held.contains("never unpinned"), "{held}");
        assert!(events_of(&s.db, REPORT).is_empty(), "nothing was written");

        // A noise mark is refused, and so is an unpin with no reason: neither settles it.
        let noise = s.call(&mut mcp, "mark", json!({"id": id, "noise": true}), "toolu_noise");
        assert!(noise.starts_with("pinned:") && noise.contains("tell the owner"), "{noise}");
        let unpin = s.call(&mut mcp, "unpin", json!({"id": id}), "toolu_unpin");
        assert!(unpin.starts_with("REFUSED") && unpin.contains("needs `because`"), "{unpin}");
        s.stop();
        let still_held = s.call(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file1");
        assert!(still_held.starts_with("REFUSED") && still_held.contains(&format!("'{id}'")), "{still_held}");

        // The re-read: a useful mark after reading the note with get, or a rewrite of the text.
        let done = if how == "mark" {
            // A rubber stamp first: a mark with no read of the note settles nothing, and the
            // hold says to read the note with get.
            let stamped = s.call(&mut mcp, "mark", json!({"id": id}), "toolu_mark");
            assert!(stamped.starts_with("marked useful"), "{stamped}");
            s.stop();
            let unread = s.call(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file1b");
            assert!(unread.starts_with("REFUSED") && unread.contains("rubber stamp") && unread.contains("read the note with get"), "{unread}");
            assert!(events_of(&s.db, REPORT).is_empty(), "nothing was written");
            let read = s.call(&mut mcp, "get", json!({"id": id}), "toolu_get");
            assert!(read.contains(id), "{read}");
            read
        } else {
            s.call(&mut mcp, "revise", json!({"id": id, "text": "Say which folder a command ran in."}), "toolu_revise")
        };
        assert!(done.contains(id) || done.starts_with("revised"), "{done}");
        s.stop();
        let filed = s.call(&mut mcp, "remember", report_args(REPORT, "demo", TLDR), "toolu_file2");
        assert!(filed.starts_with(&format!("stored '{REPORT}'")), "{how}: {filed}");
        assert!(s.stop().trim().is_empty(), "the report counts, so the Stop is silent");

        let store = EventStore::open_existing(&s.db).unwrap();
        let record = serve::eval_filing::current_validation(&store, REPORT).expect("validated at the Stop");
        assert!(record.valid, "{how}: {record:?}");
        let report = model::store::show(&store, REPORT).unwrap().text;
        assert!(report.contains("PINNED RE-READ: 1 pinned note(s)"), "{report}");
        let line = if how == "mark" { "confirmed - useful mark" } else { "rewritten - revise of its text" };
        if how == "mark" {
            assert!(report.contains("after reading it with get"), "{report}");
        }
        assert!(report.contains(&format!("'{id}': {line}")), "{report}");
        assert!(model::store::show(&store, id).unwrap().bindings.contains(&Binding::Always), "it stays pinned");
    }
}

/// A FORGED OWNER WITNESS (review round): the record of what the owner said is a plain
/// file beside the memory, so the hook refuses every Edit, Write or shell call that
/// names it, and a record that is not this session's, this note's, this reason's and
/// fresh exempts nothing. Whatever still slips past is listed for the owner.
#[test]
fn a_forged_owner_witness_is_refused_and_the_hook_will_not_write_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new(tmp.path());
    let id = "pinned-forge";
    let item = Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "Always say which folder a command ran in, before and after it.".to_string(),
        bindings: vec![Binding::Always, Binding::Target { kind: TargetKind::Path, value: "src/forge.rs".to_string() }],
        severity: None,
        project: Some("demo".to_string()),
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("a command ran with no folder named and nobody minded".to_string()),
        check: None,
    };
    seed_raw(&s.db, &item);
    {
        // In use: marked useful today.
        let mut store = EventStore::open_existing(&s.db).unwrap();
        let body = format!("{{\"marked_at\":\"{}\"}}", serve::time::now_iso8601());
        store.append_event("s", "l", "mcp", EventKind::ItemMarkedUseful, id, None, &body).unwrap();
    }
    let file = s.db.with_file_name(serve::unpin_gate::PROTECTED_FILE);
    let hook = |payload: Value| -> Value { serde_json::from_str(&s.hook(payload)).unwrap_or(Value::Null) };
    // The hook refuses a Write, an Edit and a shell command that name the file.
    for (tool, input) in [
        ("Write", json!({"file_path": file, "content": "[]"})),
        ("Edit", json!({"file_path": file, "old_string": "a", "new_string": "b"})),
        ("Bash", json!({"command": format!("echo [] > {}", file.display())})),
    ] {
        let out = hook(json!({"hook_event_name": "PreToolUse", "session_id": s.id, "cwd": s.cwd, "transcript_path": s.transcript, "tool_name": tool, "tool_input": input}));
        assert_eq!(out["decision"], "block", "{tool}: {out}");
        assert!(out["reason"].as_str().unwrap_or_default().contains("Nothing was changed"), "{out}");
    }
    // A forged record (written by hand, here) for ANOTHER session is useless: the unpin is refused.
    let because = "the owner asked for it: \"Haal pinned-forge maar los, het is verouderd.\"";
    let forged = json!([{ "id": id, "because": serve::order_earlier::plain(because), "session": "another-session", "at": serve::time::now_unix() }]);
    std::fs::write(&file, forged.to_string()).unwrap();
    let mut mcp = s.mcp();
    let refused = s.call(&mut mcp, "unpin", json!({"id": id, "because": because}), "toolu_forged");
    assert!(refused.starts_with("REFUSED") && refused.contains("useful mark in the last 90 days"), "{refused}");
    assert!(model::store::show(&EventStore::open_existing(&s.db).unwrap(), id).unwrap().bindings.contains(&Binding::Always));
    // Nothing was taken down, so nothing is listed.
    assert!(model::store::tool_unpins(&EventStore::open_existing(&s.db).unwrap(), 0, i64::MAX).unwrap().is_empty());
}
