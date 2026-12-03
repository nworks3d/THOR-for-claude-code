use super::*;
use model::item::{Binding, Check, Item, Kind, TargetKind};
use model::store;
use thor_core::event_store::EventKind;

mod checkouts_root;
mod crowding;
mod decay;
mod evaluations;
mod gate_and_refusals;
mod gate_verdict;
mod identity_and_spellings;
mod ignored_rules;
mod judgement_debt;
mod launch_and_skew;
mod note_hygiene;
mod one_reading;
mod pinned;
mod plain_summary;
mod projects;
mod proof;
mod report;
mod ship_and_backup;
mod store_lines;
mod summary_problems;
mod teeth;
mod unreadable;
mod work_clock;

fn rule(id: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: "a fixture rule".to_string(),
        bindings: vec![Binding::Always],
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("this fixture rule turns out to be wrong".to_string()),
        check: None,
    }
}

/// Write `item` straight to the log, bypassing `store::declare`'s own
/// gate entirely - the same escape hatch `serve`'s own `teeth_debt`
/// tests use (`legacy_unanswered`) for a shape the write gate no longer
/// allows to be CREATED, but a real store can still HOLD from before
/// that ground existed. `can_refuse` (and the report lines it feeds)
/// have to read whatever a store actually contains, gate-legal or not -
/// this is how a test proves that reading stays correct on a shape
/// `model::gate::declare` would now refuse outright.
fn legacy_declare(store: &mut EventStore, item: &Item) {
    let body = serde_json::to_string(item).unwrap();
    store
        .append_event("legacy", &item.id, "migration", thor_core::event_store::EventKind::FactCreated, &item.id, None, &body)
        .unwrap();
}

/// Pulls the plain integer immediately before `marker` out of a report
/// line - e.g. `number_before("teeth: 3 of 9... the other 6 can only
/// inform", " can only inform")` returns `6`. Used only by the two
/// summary-versus-named-list invariant tests below: reading the actual
/// claimed number out of the real sentence, rather than re-deriving it
/// from the fixture, is what makes those tests catch a REAL drift
/// between the two - a test that instead hard-codes what the summary
/// "should" say would not notice the summary computing a different
/// number than the list it sits next to.
fn number_before(text: &str, marker: &str) -> usize {
    let idx = text.find(marker).expect("marker must appear in the line");
    text[..idx]
        .trim_end()
        .rsplit(|c: char| !c.is_ascii_digit())
        .next()
        .filter(|s| !s.is_empty())
        .expect("a number must precede the marker")
        .parse()
        .expect("the token right before the marker must be a plain number")
}

/// Declares `n` never-judged, trigger-bound items owed to `project` -
/// shared by every evaluation-debt tail test below. NOT `rule()`'s own
/// default `Always` binding - pinned means excluded
/// from the judgement debt entirely, which is exactly the count these
/// fixtures need to actually reach.
fn declare_owed_for_eval_debt(store: &mut EventStore, n: usize, project: &str) {
    for i in 0..n {
        let id = format!("owed-{project}-{i:02}");
        let mut item = rule(&id);
        item.text = format!("fixture eval debt case {project} {i:02}");
        item.project = Some(project.to_string());
        item.bindings =
            vec![Binding::Target { kind: TargetKind::Command, value: format!("fixture-eval-command-{project}-{i:02}") }];
        store::declare(store, "s", "l", "a", &item).unwrap();
        for i in 0..serve::usefulness::JUDGEMENT_DEBT_AFTER {
            serve::deliver::record_delivery(store, &serve::deliver::nth_session("s", i), "l", serve::usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-09-08T00:00:00Z", std::slice::from_ref(&id));
        }
    }
}

/// A live evaluation-report Report, correctly tagged and scoped - the
/// exact shape `eval-command.example.md`'s own final step files with
/// `remember`.
fn report_item(id: &str, project: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Report,
        text: "fixture evaluation report".to_string(),
        bindings: vec![],
        severity: None,
        project: Some(project.to_string()),
        tags: vec!["evaluation-report".to_string()],
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    }
}

/// `item` filed the way Claude Code files one (through THOR's
/// remember tool, for a quiet evaluation of its own session) and
/// validated the way the next Stop validates it, by the shared
/// fixture - made at unix time `at` as far as the transcript tells, the
/// time its coverage is measured from. The tests calling this pair it
/// with `declare_owed_for_eval_debt` on the SAME project, on purpose, to
/// give `judgement_debt_line` something to report; the filing's session
/// saw none of those firings, so its frozen judgement list is empty.
fn declare_report_at(store: &mut EventStore, item: &Item, at: i64) {
    let transcripts = tempfile::tempdir().unwrap();
    let session = DOCTOR_EVALUATOR;
    serve::eval_filing::fixture::valid_filing_at(store, transcripts.path(), session, item, &format!("toolu_{}", item.id), at);
}

/// The evaluating session of these fixtures' reports (UUID-shaped: only
/// such a session has a transcript THOR reads).
const DOCTOR_EVALUATOR: &str = "d0c70000-0000-4000-8000-00000000d0c7";

/// Write the evaluation-debt sidecar directly, the same JSON shape
/// `serve::usefulness::update_eval_debt_state` itself writes - `doctor`
/// must read it read-only, so these tests seed it by hand rather than
/// through the Stop hook's own write path.
fn seed_eval_debt_state(db: &Path, project: &str, state: serve::usefulness::ProjectEvalState) {
    let mut all: serve::usefulness::EvalDebtState = Default::default();
    all.insert(project.to_string(), state);
    std::fs::write(serve::usefulness::eval_debt_state_path(db), serde_json::to_string(&all).unwrap()).unwrap();
}

/// An instant `serve::usefulness::eval_report_covers` will always agree
/// still covers, relative to the real "now" - regardless of what
/// wall-clock hour the test suite happens to run at. Replaces the
/// retired `start_of_today_utc` (seventh rewrite the UTC
/// calendar day it measured against is gone). Mirrors `bin/serve/tests/evaluation_debt.rs`'s
/// own test-only `recently_covered` helper.
fn recently_covered() -> i64 {
    serve::time::now_unix() - 3600
}
